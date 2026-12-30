//! Photos sent from this phone: the copy that leaves it, the upload, and the chat message.

use std::io::{BufRead, Seek};

use flate2::Crc;
use image::{DynamicImage, ImageDecoder, ImageReader, Rgba, RgbaImage, metadata::Orientation};
use serde_json::{Map, Value, json};

use crate::{
    mobile::{
        CLIENT_TYPE, ChatSession, MobileClient, ZALO_API_KEY, ZALO_APP_VERSION, bad_answer,
        decode_chat_data, encrypt_params, extract_field, extract_text, generate_sig, is_zalo_url,
        picture_url, read_response, refused, unix_ms, value_to_i64, zcid_without_prefix,
    },
    socket::OutgoingBody,
};

const UPLOAD_CONFIG: &str = "https://photo.talk.zing.vn/api/v1/video/upload-config";
/// Takes uploads only. Pictures must not load from it, so it is not in `is_zalo_url`.
const UPLOAD_HOST: &str = "photo.talk.zing.vn";
const MAX_FILE_BYTES: u64 = 100 << 20;
// shortcut: the whole photo is decoded in memory, so 200-megapixel ones are refused; let Android scale them when there is a picker.
const MAX_DECODED_BYTES: u64 = 400 << 20;
const PHOTO_SIDE: u32 = 2048;
const PIECE_BYTES: usize = 2 << 20;
const BOUNDARY: &str = "ZiNgMeMoBiLe";

pub struct Photo {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, PartialEq)]
pub struct UploadedPhoto {
    pub url: String,
    pub thumb: String,
}

/// Reads a JPEG or PNG and makes the copy to send. Errors are for the user.
pub fn read_photo(path: &std::path::Path) -> Result<Photo, String> {
    let unreadable = |error: std::io::Error| {
        log::warn!("Photo could not be read: {:?}", error.kind());
        "This photo could not be read. Choose it again.".to_string()
    };
    let file = std::fs::File::open(path).map_err(unreadable)?;
    if file.metadata().map_err(unreadable)?.len() > MAX_FILE_BYTES {
        return Err("This photo is over 100 MB. Choose a smaller one.".to_string());
    }
    prepare_photo(std::io::BufReader::new(file))
}

/// A new JPEG of at most 2048 px, made from the pixels alone: no place, date or camera details go along.
fn prepare_photo(file: impl BufRead + Seek) -> Result<Photo, String> {
    let unsupported = |error: image::ImageError| {
        log::warn!("Photo could not be decoded: {error}");
        "This picture cannot be sent. Choose a JPEG or PNG photo.".to_string()
    };
    let mut decoder = ImageReader::new(file)
        .with_guessed_format()
        .map_err(|error| unsupported(error.into()))?
        .into_decoder()
        .map_err(unsupported)?;
    if decoder.total_bytes() > MAX_DECODED_BYTES {
        return Err("This photo has too many pixels to send. Choose a smaller one.".to_string());
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let picture = DynamicImage::from_decoder(decoder).map_err(unsupported)?;
    // `thumbnail` would enlarge a small photo.
    let side = PHOTO_SIDE.min(picture.width().max(picture.height()));
    let mut picture = picture.thumbnail(side, side);
    picture.apply_orientation(orientation);
    let (width, height) = (picture.width(), picture.height());
    // JPEG has no transparency, and see-through parts of a PNG would turn black.
    let mut paper = RgbaImage::from_pixel(width, height, Rgba([255; 4]));
    image::imageops::overlay(&mut paper, &picture.to_rgba8(), 0, 0);
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
        .encode_image(&DynamicImage::ImageRgba8(paper).to_rgb8())
        .map_err(unsupported)?;
    Ok(Photo { jpeg, width, height })
}

impl MobileClient {
    /// Uploads a photo; nobody sees it until its message is sent. `progress` gets the bytes Zalo has
    /// and the total, after each piece. Dropping the future stops the upload.
    pub async fn upload_photo(
        &self,
        chat: &ChatSession,
        thread_id: i64,
        is_group: bool,
        photo: &Photo,
        progress: impl Fn(usize, usize),
    ) -> Result<UploadedPhoto, String> {
        let file_id = (unix_ms() & 0x7FFF_FFFF) as i32;
        let request = self
            .client
            .get(UPLOAD_CONFIG)
            .query(&config_params(file_id, thread_id, is_group, photo))
            .header("User-Agent", &chat.user_agent)
            .header("Accept", "*/*")
            .header("session_key", &chat.session_key);
        let config = upload_answer("upload config", request, &chat.zcid).await?;
        let mut failure = None;
        for address in upload_addresses(&config) {
            match self.upload_to(&address, chat, file_id, &photo.jpeg, &progress).await {
                Ok(uploaded) => return Ok(uploaded),
                Err(error) => failure = Some(error),
            }
        }
        Err(failure.unwrap_or_else(|| bad_answer("upload config", "no usable upload address")))
    }

    async fn upload_to(
        &self,
        address: &reqwest::Url,
        chat: &ChatSession,
        file_id: i32,
        file: &[u8],
        progress: impl Fn(usize, usize),
    ) -> Result<UploadedPhoto, String> {
        let total = file.len().div_ceil(PIECE_BYTES);
        let mut sent = 0;
        for (index, piece) in file.chunks(PIECE_BYTES).enumerate() {
            let request = self
                .client
                .post(address.clone())
                .timeout(std::time::Duration::from_secs(120))
                .query(&piece_params(chat, file_id, index + 1, total, piece)?)
                .header("Content-Type", format!("multipart/form-data; boundary={BOUNDARY}"))
                .header("ApiVer", "2")
                .header("User-Agent", &chat.user_agent)
                .header("session_key", &chat.session_key)
                .header("zcid", zcid_without_prefix(&chat.zcid))
                .header("v", "v2")
                .header("x-md-hv", format!("f=1; v={}", crc32(file)))
                .body(piece_body(piece));
            let answer = upload_answer("photo upload", request, &chat.zcid).await?;
            sent += piece.len();
            progress(sent, file.len());
            if let Some(uploaded) = uploaded_photo(&answer) {
                return Ok(uploaded);
            }
        }
        Err(bad_answer("photo upload", "no photo address on a Zalo server"))
    }
}

async fn upload_answer(
    name: &str,
    request: reqwest::RequestBuilder,
    zcid: &str,
) -> Result<Value, String> {
    let answer = read_response(name, request).await?;
    if answer.code != 0 {
        return Err(refused(name, &answer));
    }
    let data = decode_chat_data(answer.data.unwrap_or_default(), zcid)
        .map_err(|error| bad_answer(name, error))?;
    match data.get("error_code").and_then(value_to_i64) {
        None | Some(0) => Ok(data),
        Some(code) => Err(bad_answer(name, format!("Zalo error {code}"))),
    }
}

fn config_params(file_id: i32, thread_id: i64, is_group: bool, photo: &Photo) -> Value {
    json!({
        "cliFileId": file_id,
        "clientType": CLIENT_TYPE,
        "clientVersion": ZALO_APP_VERSION,
        "uploadFeature": if is_group { 4 } else { 0 },
        "numOfFiles": 0,
        "subCmd": 10,
        "key": file_id,
        "httpVer": 1,
        "destId": thread_id as i32, // the APK sends 32 bits too
        "destType": if is_group { 6 } else { 3 },
        "fileSize": photo.jpeg.len(),
        "fileName": "photo.jpg",
        "width": photo.width,
        "height": photo.height,
    })
}

/// The addresses that may get the session key and the photo. Others are left out.
fn upload_addresses(config: &Value) -> Vec<reqwest::Url> {
    let list = extract_field(config, &["listUrls"]).unwrap_or_default();
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let link = match item {
                Value::String(link) => link.clone(),
                _ => extract_text(item, &["url", "host", "uploadUrl"])?,
            };
            let url = reqwest::Url::parse(&link.trim().replacen("http://", "https://", 1)).ok()?;
            let host = url.host_str().unwrap_or_default();
            if is_zalo_url(&url) || (url.scheme() == "https" && host == UPLOAD_HOST) {
                return Some(url);
            }
            log::warn!("Refused the upload address on {host}");
            None
        })
        .collect()
}

fn piece_params(
    chat: &ChatSession,
    file_id: i32,
    number: usize,
    total: usize,
    piece: &[u8],
) -> Result<Map<String, Value>, String> {
    let inner = json!({
        "api_key": ZALO_API_KEY,
        "session_key": chat.session_key,
        "client_type": CLIENT_TYPE,
        "client_version": ZALO_APP_VERSION,
        "client_file_id": file_id,
        "total_chunk": total,
        "chunk_id": number,
        "crc": crc32(piece),
    });
    let mut params = Map::new();
    params.insert("api_key".into(), json!(ZALO_API_KEY));
    params.insert(
        "data".into(),
        json!(encrypt_params(inner.as_object().expect("an object"), &chat.zcid)?),
    );
    params.insert("encryptParams".into(), json!("1"));
    params.insert("sig".into(), json!(generate_sig(&params)));
    Ok(params)
}

fn piece_body(piece: &[u8]) -> Vec<u8> {
    let head = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"photo.jpg\"\r\n\
         Content-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n",
        piece.len()
    );
    [head.as_bytes(), piece, format!("\r\n--{BOUNDARY}--\r\n").as_bytes()].concat()
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(bytes);
    crc.sum()
}

/// `None` until Zalo has every piece.
fn uploaded_photo(answer: &Value) -> Option<UploadedPhoto> {
    let address = |keys: &[&str]| {
        keys.iter()
            .filter_map(|key| extract_text(answer, &[key]))
            .map(|link| picture_url("chat.photo", &json!({"href": link})))
            .find(|link| !link.is_empty())
    };
    let url = address(&["hd", "org", "hdUrl", "normalUrl", "normal", "url"])?;
    let thumb = address(&["thumb", "thumbUrl"]).unwrap_or_else(|| url.clone());
    Some(UploadedPhoto { url, thumb })
}

/// The socket body for an uploaded photo. As with stickers, nothing in it is encrypted with `CrypKey`.
pub fn outgoing_photo(
    photo: &Photo,
    uploaded: &UploadedPhoto,
    is_group: bool,
) -> Result<OutgoingBody, String> {
    let params = json!({
        "width": photo.width,
        "height": photo.height,
        "fileSize": photo.jpeg.len(),
        "contentId": "",
        "is_original": 0,
    })
    .to_string();
    let mut body = if is_group { Vec::new() } else { vec![32, 0, 0] }; // as in `mobile::outgoing_text`
    let mut add = |text: &str| -> Result<(), String> {
        let len = u16::try_from(text.len())
            .map_err(|_| bad_answer("photo upload", "the photo address is too long"))?;
        body.extend(len.to_le_bytes());
        body.extend(text.as_bytes());
        Ok(())
    };
    add("")?; // title
    add("")?; // caption
    add(&uploaded.url)?;
    add(&uploaded.thumb)?;
    add("")?; // the number of children, a u16 that is always 0
    add("")?; // action
    add(&params)?;
    Ok(OutgoingBody { cmd: if is_group { 201 } else { 113 }, sub_cmd: 32, body })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn photo() -> Photo {
        Photo { jpeg: vec![1, 2, 3], width: 40, height: 30 }
    }

    fn chat() -> ChatSession {
        ChatSession {
            uid: 1,
            session_key: "test-session".to_string(),
            zcid: "1_00112233445566778899AABBCCDDEEFF".to_string(),
            crypt_key: Vec::new(),
            user_agent: String::new(),
            socket: None,
        }
    }

    #[test]
    fn a_photo_is_turned_upright_and_loses_its_details() {
        // An EXIF block that says "turn a quarter to the right", with a text that must not leave the phone.
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
        exif.extend(b"SECRET-PLACE");
        let mut plain = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut plain)
            .encode_image(&image::RgbImage::from_pixel(3000, 1000, image::Rgb([200, 10, 10])))
            .unwrap();
        let mut file = plain[..2].to_vec();
        file.extend([0xFF, 0xE1]);
        file.extend((exif.len() as u16 + 2).to_be_bytes());
        file.extend(&exif);
        file.extend(&plain[2..]);

        let photo = prepare_photo(Cursor::new(file)).unwrap();
        assert_eq!((photo.width, photo.height), (683, 2048));
        for detail in [&b"Exif"[..], b"SECRET-PLACE"] {
            assert!(!photo.jpeg.windows(detail.len()).any(|part| part == detail));
        }
        let sent = image::load_from_memory(&photo.jpeg).unwrap();
        assert_eq!((sent.width(), sent.height()), (683, 2048));
    }

    #[test]
    fn see_through_png_becomes_white_and_other_files_are_refused() {
        let mut png = Cursor::new(Vec::new());
        RgbaImage::from_pixel(8, 4, Rgba([0; 4])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        png.set_position(0);
        let photo = prepare_photo(png).unwrap();
        assert_eq!((photo.width, photo.height), (8, 4));
        assert_eq!(image::load_from_memory(&photo.jpeg).unwrap().to_rgb8()[(0, 0)].0, [255; 3]);
        assert!(prepare_photo(Cursor::new(b"RIFF....WEBPVP8 ".to_vec())).is_err());
    }

    #[test]
    fn the_config_request_names_the_chat() {
        let single = config_params(7, 204_278_670, false, &photo());
        assert_eq!(single["destId"], 204_278_670);
        assert_eq!((&single["uploadFeature"], &single["destType"]), (&json!(0), &json!(3)));
        assert_eq!((&single["cliFileId"], &single["key"], &single["fileSize"]), (&json!(7), &json!(7), &json!(3)));
        let group = config_params(7, 9, true, &photo());
        assert_eq!((&group["uploadFeature"], &group["destType"]), (&json!(4), &json!(6)));
    }

    #[test]
    fn only_zalo_servers_get_the_session_key() {
        let config = json!({"listUrls": [
            "https://up1.zaloapp.com/upload?x=1",
            {"url": "https://photo.talk.zing.vn/upload"},
            "http://up2.zalo.me/upload",
            "https://zaloapp.com.example.com/upload",
            "https://other.talk.zing.vn/upload",
            "https://photo.talk.zing.vn@example.com/upload",
            "ftp://up1.zaloapp.com/upload",
            "not an address",
            5,
        ]});
        let addresses: Vec<_> = upload_addresses(&config).iter().map(ToString::to_string).collect();
        assert_eq!(
            addresses,
            [
                "https://up1.zaloapp.com/upload?x=1",
                "https://photo.talk.zing.vn/upload",
                "https://up2.zalo.me/upload",
            ]
        );
        assert!(upload_addresses(&json!({})).is_empty());
        // Uploads may go there, but received pictures may not load from there.
        assert!(!is_zalo_url(&reqwest::Url::parse("https://photo.talk.zing.vn/a.jpg").unwrap()));
    }

    #[test]
    fn a_piece_carries_its_number_and_checksum() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let params = piece_params(&chat(), 7, 2, 3, b"123456789").unwrap();
        let mut unsigned = params.clone();
        unsigned.remove("sig");
        assert_eq!(params["sig"], generate_sig(&unsigned));
        let inner = decode_chat_data(params["data"].clone(), &chat().zcid).unwrap();
        assert_eq!((&inner["chunk_id"], &inner["total_chunk"]), (&json!(2), &json!(3)));
        assert_eq!((&inner["crc"], &inner["client_file_id"]), (&json!(0xCBF4_3926_u32), &json!(7)));
        assert_eq!(
            piece_body(b"abc"),
            b"--ZiNgMeMoBiLe\r\nContent-Disposition: form-data; name=\"file\"; filename=\"photo.jpg\"\r\n\
              Content-Type: application/octet-stream\r\nContent-Length: 3\r\n\r\nabc\r\n--ZiNgMeMoBiLe--\r\n"
        );
    }

    #[test]
    fn the_uploaded_address_must_be_on_a_zalo_server() {
        let answer = json!({"org": "https://f1.zdn.vn/a.jpg", "thumb": "http://t1.zdn.vn/a.jpg", "hd": ""});
        let expected = UploadedPhoto {
            url: "https://f1.zdn.vn/a.jpg".to_string(),
            thumb: "https://t1.zdn.vn/a.jpg".to_string(),
        };
        assert_eq!(uploaded_photo(&answer), Some(expected));
        let no_thumb = uploaded_photo(&json!({"hd": "https://f1.zdn.vn/b.jpg"})).unwrap();
        assert_eq!(no_thumb.thumb, no_thumb.url);
        assert_eq!(uploaded_photo(&json!({"org": "https://example.com/a.jpg"})), None);
        assert_eq!(uploaded_photo(&json!({"isFinish": 0})), None);
    }

    #[test]
    fn photo_bodies_match_the_apk() {
        let uploaded = UploadedPhoto { url: "U".to_string(), thumb: "TT".to_string() };
        let params = br#"{"contentId":"","fileSize":3,"height":30,"is_original":0,"width":40}"#;
        let mut fields = vec![0, 0, 0, 0, 1, 0, b'U', 2, 0, b'T', b'T', 0, 0, 0, 0, params.len() as u8, 0];
        fields.extend(params);
        let single = outgoing_photo(&photo(), &uploaded, false).unwrap();
        assert_eq!((single.cmd, single.sub_cmd), (113, 32));
        assert_eq!(single.body, [&[32, 0, 0][..], &fields].concat());
        let group = outgoing_photo(&photo(), &uploaded, true).unwrap();
        assert_eq!((group.cmd, group.sub_cmd, group.body), (201, 32, fields));
    }
}
