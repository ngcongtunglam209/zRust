//! Photos, videos and files sent from this phone: what leaves it, the upload, and the chat message.
//! Also the download of files and videos that others send.

use std::{
    fs::File,
    io::{BufRead, Cursor, Read, Seek, Write},
    path::{Path, PathBuf},
};

use flate2::Crc;
use image::{DynamicImage, ImageDecoder, ImageReader, Rgba, RgbaImage, metadata::Orientation};
use md5::{Digest, Md5};
use serde_json::{Map, Value, json};

use crate::{
    history::MY_CLOUD,
    mobile::{
        AttachedFile, CLIENT_TYPE, ChatSession, MobileClient, ZALO_API_KEY, ZALO_APP_VERSION, bad_answer,
        build_client, client_builder, decode_chat_data, encrypt_params, extract_field, extract_text,
        generate_sig, is_zalo_url, no_answer, picture_url, read_response, refused, unix_ms, value_to_i64, zcid_without_prefix,
    },
    socket::OutgoingBody,
};

const UPLOAD_CONFIG: &str = "https://photo.talk.zing.vn/api/v1/video/upload-config";
/// Takes uploads only. Pictures must not load from it, so it is not in `is_zalo_url`.
const UPLOAD_HOST: &str = "photo.talk.zing.vn";
/// Zalo's upload servers, seen live in its upload config; the domain uses Zalo's name servers.
const UPLOAD_DOMAIN: &str = ".dlmd.me";
const MAX_FILE_BYTES: u64 = 100 << 20;
// shortcut: the whole photo is decoded in memory, so 200-megapixel ones are refused; Android scales them first from version 9, do it for older ones if they turn up.
const MAX_DECODED_BYTES: u64 = 400 << 20;
const PHOTO_SIDE: u32 = 2048;
const PIECE_BYTES: u64 = 2 << 20;
const BOUNDARY: &str = "ZiNgMeMoBiLe";

/// What the user picked, and how to send it.
pub enum SendAs {
    Photo,
    /// `name` is the file's own name, which the chat shows. Show `FILE_NOTE` before sending.
    File { name: String },
    /// An MP4 video. Android must supply the rest: `poster` is a JPEG or PNG of one frame, and the
    /// size is the one the user sees, after any rotation. Show `VIDEO_NOTE` before sending.
    Video { poster: PathBuf, width: u32, height: u32, duration_ms: u64 },
}

/// The user must see this before a file is sent. Photos do not need it.
#[allow(dead_code)]
pub const FILE_NOTE: &str =
    "The file is sent unchanged, with its name. It can contain your location, your name or other details.";

/// The user must see this before a video is sent.
#[allow(dead_code)]
pub const VIDEO_NOTE: &str =
    "The video is sent unchanged. It can contain your location or other details.";

/// What `upload` sends and `outgoing_media` tells the chat about.
pub struct Media {
    name: String,
    source: Box<dyn Source>,
    size: u64,
    crc: u32,
    /// The picture that stands for a video.
    poster: Option<Box<Media>>,
    pub kind: Kind,
}

trait Source: Read + Seek + Send {}
impl<T: Read + Seek + Send> Source for T {}

#[derive(Debug, PartialEq)]
pub enum Kind {
    Photo { width: u32, height: u32 },
    File { md5: String },
    Video { width: u32, height: u32, duration_ms: u64 },
}

#[derive(Debug, PartialEq)]
pub struct Uploaded {
    pub url: String,
    pub thumb: String,
}

/// Gets what the user picked ready to upload. Errors are for the user.
pub fn read(path: &Path, send_as: SendAs) -> Result<Media, String> {
    match send_as {
        SendAs::Photo => prepare_photo(std::io::BufReader::new(open(path)?)),
        SendAs::File { name } => prepare_file(open(path)?, &name),
        SendAs::Video { poster, width, height, duration_ms } => {
            let mut file = open(path)?;
            let mut head = [0; 8];
            file.read_exact(&mut head).and_then(|()| file.rewind()).map_err(unreadable)?;
            if !head.ends_with(b"ftyp") {
                return Err("This video cannot be sent. Choose an MP4 video, or send it as a file.".to_string());
            }
            let poster = prepare_photo(std::io::BufReader::new(open(&poster)?))?;
            Ok(Media {
                poster: Some(Box::new(poster)),
                kind: Kind::Video { width, height, duration_ms },
                ..prepare_file(file, "video.mp4")?
            })
        }
    }
}

/// Opens a file that is small enough to send.
fn open(path: &Path) -> Result<File, String> {
    let file = File::open(path).map_err(unreadable)?;
    match file.metadata().map_err(unreadable)?.len() {
        0 => Err("This file is empty. Choose another one.".to_string()),
        1..=MAX_FILE_BYTES => Ok(file),
        _ => Err("This file is over 100 MB. Choose a smaller one.".to_string()),
    }
}

fn unreadable(error: std::io::Error) -> String {
    log::warn!("The file to send could not be read: {:?}", error.kind());
    "This file could not be read. Choose it again.".to_string()
}

/// Reads the file once for its checksums. `upload` reads it again piece by piece.
fn prepare_file(mut file: File, name: &str) -> Result<Media, String> {
    let (mut crc, mut md5, mut size) = (Crc::new(), Md5::new(), 0);
    let mut block = vec![0; 64 << 10];
    loop {
        let len = file.read(&mut block).map_err(unreadable)?;
        if len == 0 {
            break;
        }
        crc.update(&block[..len]);
        md5.update(&block[..len]);
        size += len as u64;
    }
    Ok(Media {
        name: name.trim().to_string(),
        source: Box::new(file),
        size,
        crc: crc.sum(),
        poster: None,
        kind: Kind::File { md5: hex::encode(md5.finalize()) },
    })
}

/// A new JPEG of at most 2048 px, made from the pixels alone: no place, date or camera details go along.
fn prepare_photo(file: impl BufRead + Seek) -> Result<Media, String> {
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
    Ok(Media {
        name: "photo.jpg".to_string(),
        size: jpeg.len() as u64,
        crc: crc32(&jpeg),
        source: Box::new(Cursor::new(jpeg)),
        poster: None,
        kind: Kind::Photo { width, height },
    })
}

impl MobileClient {
    /// Uploads a photo, video or file; nobody sees it until its message is sent. `progress` gets the bytes Zalo has
    /// and the total, after each piece. Dropping the future stops the upload.
    pub async fn upload(
        &self,
        chat: &ChatSession,
        thread_id: i64,
        is_group: bool,
        media: &mut Media,
        progress: impl Fn(u64, u64),
    ) -> Result<Uploaded, String> {
        let poster = match &mut media.poster {
            Some(poster) => {
                Some(self.upload_one(chat, thread_id, is_group, poster, |_, _| {}).await?.thumb)
            }
            None => None,
        };
        let uploaded = self.upload_one(chat, thread_id, is_group, media, progress).await?;
        Ok(Uploaded { thumb: poster.unwrap_or(uploaded.thumb), ..uploaded })
    }

    async fn upload_one(
        &self,
        chat: &ChatSession,
        thread_id: i64,
        is_group: bool,
        media: &mut Media,
        progress: impl Fn(u64, u64),
    ) -> Result<Uploaded, String> {
        let file_id = (unix_ms() & 0x7FFF_FFFF) as i32;
        let request = self
            .client
            .get(UPLOAD_CONFIG)
            .query(&config_params(file_id, thread_id, is_group, media))
            .header("User-Agent", &chat.user_agent)
            .header("Accept", "*/*")
            .header("session_key", &chat.session_key);
        let config = upload_answer("upload config", request, &chat.zcid).await?;
        let mut failure = None;
        for address in upload_addresses(&config) {
            match self.upload_to(&address, chat, file_id, media, &progress).await {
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
        media: &mut Media,
        progress: impl Fn(u64, u64),
    ) -> Result<Uploaded, String> {
        log::info!("Upload to {}", address.host_str().unwrap_or("?"));
        media.source.rewind().map_err(unreadable)?;
        let total = media.size.div_ceil(PIECE_BYTES);
        let mut sent = 0;
        let mut last = Value::Null;
        for number in 1..=total {
            let piece = next_piece(&mut *media.source, media.size - sent)?;
            let request = self
                .client
                .post(address.clone())
                .timeout(std::time::Duration::from_secs(120))
                .query(&piece_params(chat, file_id, number, total, &piece)?)
                .header("Content-Type", format!("multipart/form-data; boundary={BOUNDARY}"))
                .header("ApiVer", "2")
                .header("User-Agent", &chat.user_agent)
                .header("session_key", &chat.session_key)
                .header("zcid", zcid_without_prefix(&chat.zcid))
                .header("v", "v2")
                .header("x-md-hv", format!("f=1; v={}", media.crc))
                .body(piece_body(&media.name, &piece));
            let answer = upload_answer("upload", request, &chat.zcid).await?;
            sent += piece.len() as u64;
            progress(sent, media.size);
            if let Some(uploaded) = uploaded(&answer) {
                log::info!("Upload answer: {}", answer_shape(&answer));
                return Ok(uploaded);
            }
            last = answer;
        }
        log::warn!("Upload answer without a usable address: {}", answer_shape(&last));
        Err(bad_answer("upload", "no file address on a Zalo server"))
    }
}

/// A download starts only when the user taps and carries no key, so unlike pictures it may come from
/// the servers that keep Zalo's videos.
fn is_download_url(url: &reqwest::Url) -> bool {
    is_zalo_url(url)
        || (url.scheme() == "https" && url.host_str().is_some_and(|host| host.ends_with(UPLOAD_DOMAIN)))
}

/// Tells the server nothing about the app, the account or the phone.
fn download_client() -> reqwest::ClientBuilder {
    client_builder(is_download_url)
        .read_timeout(std::time::Duration::from_secs(30))
        .referer(false)
        .no_gzip()
}

/// Saves a received file or video at `path`, which must not exist yet. `progress` gets the bytes so
/// far and the total, 0 if unknown. After an error, or if the future is dropped, the caller must
/// delete what is at `path`.
pub async fn download(file: &AttachedFile, path: &Path, progress: impl Fn(u64, u64)) -> Result<(), String> {
    let url = reqwest::Url::parse(&file.url).ok();
    let Some(url) = url.as_ref().filter(|url| is_download_url(url)) else {
        let host = url.as_ref().and_then(|url| url.host_str()).unwrap_or("?");
        log::warn!("Refused the download address on {host}");
        return Err("This is not on one of Zalo's servers, so zrust does not download it.".to_string());
    };
    if file.size > MAX_FILE_BYTES {
        return Err(too_large());
    }
    let request = build_client(download_client())?.get(url.clone());
    receive(request, file, path, MAX_FILE_BYTES, progress).await
}

fn too_large() -> String {
    "This is over 100 MB, which is too large for zrust.".to_string()
}

async fn receive(
    request: reqwest::RequestBuilder,
    file: &AttachedFile,
    path: &Path,
    max_bytes: u64,
    progress: impl Fn(u64, u64),
) -> Result<(), String> {
    const PROGRESS_BYTES: u64 = 256 << 10;
    let unsaved = |error: std::io::Error| {
        log::error!("Could not save a download: {:?}", error.kind());
        "zrust could not save to this phone. Free some space, then try again.".to_string()
    };
    let mut response = request.send().await.map_err(|error| no_answer("Download", error))?;
    let (status, length) = (response.status(), response.content_length());
    log::info!(
        "Download: HTTP {status} from {}, {length:?} bytes, {} expected",
        response.url().host_str().unwrap_or("?"),
        file.size
    );
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err("Zalo no longer has this. It keeps files and videos only for a while.".to_string());
    }
    if !status.is_success() {
        return Err("Zalo did not let zrust download this.".to_string());
    }
    let total = length.unwrap_or(file.size);
    if total > max_bytes {
        return Err(too_large());
    }
    std::fs::create_dir_all(path.parent().unwrap_or(path)).map_err(unsaved)?;
    let mut saved = File::create_new(path).map_err(unsaved)?;
    let (mut md5, mut received) = (Md5::new(), 0);
    while let Some(chunk) = response.chunk().await.map_err(|error| no_answer("Download", error))? {
        let before = received;
        received += chunk.len() as u64;
        if received > max_bytes {
            return Err(too_large());
        }
        md5.update(&chunk);
        saved.write_all(&chunk).map_err(unsaved)?;
        if before / PROGRESS_BYTES != received / PROGRESS_BYTES {
            progress(received, total);
        }
    }
    if !file.md5.is_empty() && hex::encode(md5.finalize()) != file.md5 {
        log::warn!("Download: {received} bytes with another checksum");
        return Err("This did not arrive the way it was sent, so zrust deleted it.".to_string());
    }
    Ok(())
}

/// The next bytes to upload, when `left` bytes are still to be sent.
fn next_piece(source: &mut dyn Source, left: u64) -> Result<Vec<u8>, String> {
    let len = left.min(PIECE_BYTES);
    let mut piece = Vec::with_capacity(len as usize);
    source.take(len).read_to_end(&mut piece).map_err(unreadable)?;
    if piece.len() as u64 != len {
        return Err("This file changed while it was being sent. Choose it again.".to_string());
    }
    Ok(piece)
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

fn config_params(file_id: i32, thread_id: i64, is_group: bool, media: &Media) -> Value {
    // The APK's numbers. Zalo also takes a file as a video (2), but then keeps it on its video servers.
    let (feature, width, height) = match media.kind {
        Kind::Photo { width, height } if is_group => (5, width, height),
        Kind::Photo { width, height } => (if thread_id == MY_CLOUD { 9 } else { 0 }, width, height),
        Kind::Video { width, height, .. } => (2, width, height),
        Kind::File { .. } => (if is_group { 12 } else { 11 }, 0, 0),
    };
    json!({
        "cliFileId": file_id,
        "clientType": CLIENT_TYPE,
        "clientVersion": ZALO_APP_VERSION,
        "uploadFeature": feature,
        "numOfFiles": 0,
        "subCmd": 0,
        "key": file_id,
        "httpVer": 1,
        "destId": thread_id as i32, // the APK sends 32 bits too
        "destType": if is_group { 6 } else { 3 },
        "fileSize": media.size,
        "fileName": media.name,
        "width": width,
        "height": height,
    })
}

/// The addresses that may get the session key and the file. Others are left out.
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
            if is_zalo_url(&url) || (url.scheme() == "https" && (host == UPLOAD_HOST || host.ends_with(UPLOAD_DOMAIN))) {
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
    number: u64,
    total: u64,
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

fn piece_body(name: &str, piece: &[u8]) -> Vec<u8> {
    // These would end the name early or start a new header.
    let name = name.replace(|c: char| c.is_control() || matches!(c, '"' | '\\'), "_");
    let head = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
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

/// Keys only, and for a link its host: the rest of a link names the file.
fn answer_shape(answer: &Value) -> String {
    let field = |(key, value): (&String, &Value)| match value {
        Value::String(text) => match reqwest::Url::parse(text) {
            Ok(url) => format!("{key}=link on {}", url.host_str().unwrap_or("?")),
            Err(_) => format!("{key}=str({})", text.len()),
        },
        Value::Object(_) | Value::Array(_) => format!("{key}=nested"),
        _ => format!("{key}=value"),
    };
    answer.as_object().map_or("not an object".into(), |object| {
        object.iter().map(field).collect::<Vec<_>>().join(", ")
    })
}

/// `None` until Zalo has every piece.
fn uploaded(answer: &Value) -> Option<Uploaded> {
    let address = |keys: &[&str]| {
        keys.iter()
            .filter_map(|key| extract_text(answer, &[key]))
            .map(|link| {
                let picture = picture_url("chat.photo", &json!({"href": link}));
                if !picture.is_empty() {
                    return picture;
                }
                // Files come back on the upload domain. zrust only passes the link on, it never loads it.
                let link = link.trim().replacen("http://", "https://", 1);
                let ours = reqwest::Url::parse(&link).is_ok_and(|url| {
                    url.scheme() == "https" && url.host_str().is_some_and(|host| host.ends_with(UPLOAD_DOMAIN))
                });
                if ours { link } else { String::new() }
            })
            .find(|link| !link.is_empty())
    };
    let url = address(&["hd", "org", "hdUrl", "normalUrl", "normal", "fileUrl", "url"])?;
    let thumb = address(&["thumb", "thumbUrl"]).unwrap_or_else(|| url.clone());
    Some(Uploaded { url, thumb })
}

/// The socket body for an uploaded photo, video or file. As with stickers, nothing in it is encrypted with `CrypKey`.
pub fn outgoing_media(
    media: &Media,
    uploaded: &Uploaded,
    is_group: bool,
) -> Result<OutgoingBody, String> {
    let (sub_cmd, title, thumb, params) = match &media.kind {
        Kind::Photo { width, height } => {
            let params = json!({
                "width": width,
                "height": height,
                "fileSize": media.size,
                "contentId": "",
                "is_original": 0,
            });
            (32, "", uploaded.thumb.as_str(), params)
        }
        Kind::File { md5 } => {
            let extension = Path::new(&media.name).extension().unwrap_or_default();
            let params = json!({
                "fileSize": media.size.to_string(), // text in the APK too
                "checksum": md5,
                "fileExt": extension.to_string_lossy().to_lowercase(),
                "tWidth": 0,
                "tHeight": 0,
                "duration": 0,
                "fType": 1,
                "fdata": "",
            });
            (46, media.name.as_str(), "", params)
        }
        Kind::Video { width, height, duration_ms } => {
            let params = json!({
                "duration": duration_ms / 1000 * 1000, // the APK leaves out part of a second too
                "video_original_width": width,
                "video_original_height": height,
                "video_width": width,
                "video_height": height,
                "video_rotation": 0,
                "fileSize": media.size,
                "isHD": 0,
            });
            (44, "", uploaded.thumb.as_str(), params)
        }
    };
    let mut body = if is_group { Vec::new() } else { vec![sub_cmd, 0, 0] }; // as in `mobile::outgoing_text`
    let params = params.to_string();
    // The empty ones are the caption, the number of children (a u16 that is always 0) and the action.
    for text in [title, "", &uploaded.url, thumb, "", "", &params] {
        let len = u16::try_from(text.len())
            .map_err(|_| "This file's name is too long to send. Shorten it first.".to_string())?;
        body.extend(len.to_le_bytes());
        body.extend(text.as_bytes());
    }
    Ok(OutgoingBody { cmd: if is_group { 201 } else { 113 }, sub_cmd, body })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The notes that the user sees before sending are texts of the Kotlin interface.
    #[test]
    fn the_interface_shows_the_notes() {
        let texts = include_str!("../android/src/main/res/values/strings.xml");
        assert!(texts.contains(FILE_NOTE) && texts.contains(VIDEO_NOTE));
    }

    fn photo() -> Media {
        Media {
            name: "photo.jpg".to_string(),
            source: Box::new(Cursor::new(vec![1, 2, 3])),
            size: 3,
            crc: 0,
            poster: None,
            kind: Kind::Photo { width: 40, height: 30 },
        }
    }

    fn bytes(media: &mut Media) -> Vec<u8> {
        next_piece(&mut *media.source, media.size).unwrap()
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

        let mut photo = prepare_photo(Cursor::new(file)).unwrap();
        let jpeg = bytes(&mut photo);
        assert_eq!(photo.kind, Kind::Photo { width: 683, height: 2048 });
        for detail in [&b"Exif"[..], b"SECRET-PLACE"] {
            assert!(!jpeg.windows(detail.len()).any(|part| part == detail));
        }
        let sent = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((sent.width(), sent.height()), (683, 2048));
    }

    #[test]
    fn see_through_png_becomes_white_and_other_files_are_refused() {
        let mut png = Cursor::new(Vec::new());
        RgbaImage::from_pixel(8, 4, Rgba([0; 4])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        png.set_position(0);
        let mut photo = prepare_photo(png).unwrap();
        assert_eq!(photo.kind, Kind::Photo { width: 8, height: 4 });
        assert_eq!(image::load_from_memory(&bytes(&mut photo)).unwrap().to_rgb8()[(0, 0)].0, [255; 3]);
        assert!(prepare_photo(Cursor::new(b"RIFF....WEBPVP8 ".to_vec())).is_err());
    }

    #[test]
    fn the_config_request_names_the_chat() {
        let single = config_params(7, 42, false, &photo());
        assert_eq!((&single["destId"], &single["subCmd"]), (&json!(42), &json!(0)));
        assert_eq!((&single["uploadFeature"], &single["destType"]), (&json!(0), &json!(3)));
        assert_eq!((&single["cliFileId"], &single["key"], &single["fileSize"]), (&json!(7), &json!(7), &json!(3)));
        let group = config_params(7, 9, true, &photo());
        assert_eq!((&group["uploadFeature"], &group["destType"]), (&json!(5), &json!(6)));
        let cloud = config_params(7, MY_CLOUD, false, &photo());
        assert_eq!((&cloud["uploadFeature"], &cloud["destId"]), (&json!(9), &json!(MY_CLOUD)));
        let file = Media { name: "a.pdf".to_string(), kind: Kind::File { md5: String::new() }, ..photo() };
        for (chat, is_group, feature) in [(42, false, 11), (MY_CLOUD, false, 11), (9, true, 12)] {
            let file = config_params(7, chat, is_group, &file);
            assert_eq!((&file["uploadFeature"], &file["fileName"]), (&json!(feature), &json!("a.pdf")));
        }
    }

    #[test]
    fn only_zalo_servers_get_the_session_key() {
        let config = json!({"listUrls": [
            "https://up1.zaloapp.com/upload?x=1",
            {"url": "https://photo.talk.zing.vn/upload"},
            "http://up2.zalo.me/upload",
            "https://video-1.dlmd.me/upload",
            "https://dlmd.me.example.com/upload",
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
                "https://video-1.dlmd.me/upload",
            ]
        );
        assert!(upload_addresses(&json!({})).is_empty());
        // Uploads may go there, but received pictures may not load from there.
        assert!(!is_zalo_url(&reqwest::Url::parse("https://photo.talk.zing.vn/a.jpg").unwrap()));
        assert!(!is_zalo_url(&reqwest::Url::parse("https://video-1.dlmd.me/a.jpg").unwrap()));
    }

    #[test]
    fn downloads_come_only_from_zalo() {
        let allowed = |link: &str| is_download_url(&reqwest::Url::parse(link).unwrap());
        for link in ["https://f1.zdn.vn/a", "https://f1.dlfl.vn/a", "https://f1.dlmd.me/a"] {
            assert!(allowed(link), "{link}");
        }
        for link in [
            "http://f1.dlmd.me/a",
            "http://f1.zdn.vn/a",
            "ftp://f1.dlmd.me/a",
            "https://dlmd.me.example.com/a",
            "https://evildlmd.me/a",
            "https://f1.dlmd.me@example.com/a",
            "https://photo.talk.zing.vn/a",
            "https://127.0.0.1/a",
        ] {
            assert!(!allowed(link), "{link}");
        }
    }

    #[tokio::test]
    async fn a_download_is_plain_limited_and_checked() {
        use crate::mobile::redirects_to;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = vec![0; 4096];
                let len = stream.read(&mut request).await.unwrap();
                let request = String::from_utf8_lossy(&request[..len]).to_lowercase();
                let mut lines = request.lines();
                let path = lines.next().unwrap().split(' ').nth(1).unwrap().to_string();
                let headers: Vec<_> = lines.filter_map(|line| Some(line.split_once(':')?.0)).collect();
                assert!(headers.iter().all(|name| ["accept", "host"].contains(name)), "{headers:?}");
                let (head, body) = match path.as_str() {
                    "/moved" => ("302 Found\r\nLocation: /file\r\nContent-Length: 0", ""),
                    "/away" => ("302 Found\r\nLocation: /elsewhere\r\nContent-Length: 0", ""),
                    "/gone" => ("404 Not Found\r\nContent-Length: 0", ""),
                    "/large" => ("200 OK\r\nContent-Length: 11", "hello worlds"),
                    "/endless" => ("200 OK", "hello worlds"),
                    "/file" => ("200 OK\r\nContent-Length: 5", "hello"),
                    _ => panic!("asked for {path}"),
                };
                let answer = format!("HTTP/1.1 {head}\r\nConnection: close\r\n\r\n{body}");
                let _ = stream.write_all(answer.as_bytes()).await;
            }
        });
        let strict = download_client().https_only(false).no_proxy().build().unwrap();
        // The test server is not Zalo's, so following a redirect needs another rule.
        let client = download_client()
            .https_only(false)
            .no_proxy()
            .redirect(redirects_to(|url| url.path() == "/file"))
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("zrust-download-{}", std::process::id()));
        let path = dir.join("downloads").join("1");
        let mut file = AttachedFile {
            url: String::new(),
            name: "a.txt".to_string(),
            size: 5,
            md5: "5d41402abc4b2a76b9719d911017c592".to_string(),
            is_video: false,
        };
        let get = |at: &str| client.get(format!("http://{address}{at}"));
        receive(get("/moved"), &file, &path, 10, |_, _| {}).await.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"hello");
        // Nothing is written over.
        assert!(receive(get("/file"), &file, &path, 10, |_, _| {}).await.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"hello");

        for (at, error) in [
            ("/away", "Zalo did not let"),
            ("/gone", "Zalo no longer has"),
            ("/large", "This is over 100 MB"),
            ("/endless", "This is over 100 MB"),
        ] {
            let _ = std::fs::remove_file(&path);
            let result = receive(get(at), &file, &path, 10, |_, _| {}).await;
            assert!(result.unwrap_err().starts_with(error), "{at}");
        }
        let request = strict.get(format!("http://{address}/moved"));
        assert!(receive(request, &file, &path, 10, |_, _| {}).await.unwrap_err().starts_with("Zalo did not let"));
        file.md5 = "0".repeat(32);
        let _ = std::fs::remove_file(&path);
        let result = receive(get("/file"), &file, &path, 10, |_, _| {}).await;
        assert!(result.unwrap_err().starts_with("This did not arrive"));
        std::fs::remove_dir_all(dir).unwrap();
        assert!(!server.is_finished());
        server.abort();

        // These stop before the network.
        file.url = "https://example.com/a".to_string();
        assert!(download(&file, &path, |_, _| {}).await.unwrap_err().starts_with("This is not on"));
        file.url = "https://f1.dlmd.me/a".to_string();
        file.size = MAX_FILE_BYTES + 1;
        assert_eq!(download(&file, &path, |_, _| {}).await, Err(too_large()));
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
            piece_body("a\"\r\nb.pdf", b"abc"),
            b"--ZiNgMeMoBiLe\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a___b.pdf\"\r\n\
              Content-Type: application/octet-stream\r\nContent-Length: 3\r\n\r\nabc\r\n--ZiNgMeMoBiLe--\r\n"
        );
    }

    #[test]
    fn the_uploaded_address_must_be_on_a_zalo_server() {
        let answer = json!({"org": "https://f1.zdn.vn/a.jpg", "thumb": "http://t1.zdn.vn/a.jpg", "hd": ""});
        let expected = Uploaded {
            url: "https://f1.zdn.vn/a.jpg".to_string(),
            thumb: "https://t1.zdn.vn/a.jpg".to_string(),
        };
        assert_eq!(uploaded(&answer), Some(expected));
        let no_thumb = uploaded(&json!({"hd": "https://f1.zdn.vn/b.jpg"})).unwrap();
        assert_eq!(no_thumb.thumb, no_thumb.url);
        assert_eq!(uploaded(&json!({"org": "https://example.com/a.jpg"})), None);
        assert_eq!(uploaded(&json!({"isFinish": 0})), None);
        let file = uploaded(&json!({"org": "http://f1-zvc.dlmd.me/a"})).unwrap();
        assert_eq!(file.url, "https://f1-zvc.dlmd.me/a");
        assert_eq!(uploaded(&json!({"org": "https://dlmd.me.example.com/a"})), None);
        let shape = answer_shape(&json!({"fileUrl": "https://a.example.com/secret-name.pdf", "n": 1}));
        assert_eq!(shape, "fileUrl=link on a.example.com, n=value");
    }

    #[test]
    fn photo_bodies_match_the_apk() {
        let uploaded = Uploaded { url: "U".to_string(), thumb: "TT".to_string() };
        let params = br#"{"contentId":"","fileSize":3,"height":30,"is_original":0,"width":40}"#;
        let mut fields = vec![0, 0, 0, 0, 1, 0, b'U', 2, 0, b'T', b'T', 0, 0, 0, 0, params.len() as u8, 0];
        fields.extend(params);
        let single = outgoing_media(&photo(), &uploaded, false).unwrap();
        assert_eq!((single.cmd, single.sub_cmd), (113, 32));
        assert_eq!(single.body, [&[32, 0, 0][..], &fields].concat());
        let group = outgoing_media(&photo(), &uploaded, true).unwrap();
        assert_eq!((group.cmd, group.sub_cmd, group.body), (201, 32, fields));
    }

    #[test]
    fn a_file_is_read_unchanged_and_named_in_its_message() {
        let path = std::env::temp_dir().join(format!("zrust-media-{}", std::process::id()));
        let read = |len: u64| {
            File::create(&path).unwrap().set_len(len).unwrap();
            super::read(&path, SendAs::File { name: "x".to_string() })
        };
        let refused = read(0).is_err() && read(MAX_FILE_BYTES + 1).is_err();
        let mut large = read(PIECE_BYTES + 5).unwrap();
        large.source.rewind().unwrap();
        let pieces = [PIECE_BYTES + 5, 5, 1].map(|left| next_piece(&mut *large.source, left));
        std::fs::write(&path, b"abc").unwrap();
        let mut file = super::read(&path, SendAs::File { name: " Report.PDF ".to_string() }).unwrap();
        file.source.rewind().unwrap();
        let content = bytes(&mut file);
        drop((large, file.source));
        std::fs::remove_file(&path).unwrap();
        assert!(refused);
        // The third piece would be past the end, as in a file that became shorter.
        assert_eq!(pieces.map(|piece| piece.ok().map(|piece| piece.len() as u64)), [Some(PIECE_BYTES), Some(5), None]);
        assert_eq!((content, file.size, file.crc), (b"abc".to_vec(), 3, crc32(b"abc")));
        let file = Media { source: Box::new(Cursor::new([])), ..file };

        let uploaded = Uploaded { url: "U".to_string(), thumb: "U".to_string() };
        let params = br#"{"checksum":"900150983cd24fb0d6963f7d28e17f72","duration":0,"fType":1,"fdata":"","fileExt":"pdf","fileSize":"3","tHeight":0,"tWidth":0}"#;
        let mut fields = b"\x0a\0Report.PDF\0\0\x01\0U\0\0\0\0\0\0".to_vec();
        fields.extend([params.len() as u8, 0]);
        fields.extend(params);
        let single = outgoing_media(&file, &uploaded, false).unwrap();
        assert_eq!((single.cmd, single.sub_cmd), (113, 46));
        assert_eq!(single.body, [&[46, 0, 0][..], &fields].concat());
        let long = Media { name: "n".repeat(70_000), ..file };
        assert!(outgoing_media(&long, &uploaded, false).is_err());
    }

    #[test]
    fn a_video_needs_mp4_and_a_poster_and_keeps_its_name_here() {
        let folder = std::env::temp_dir().join(format!("zrust-video-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (path, poster) = (folder.join("Private name.mp4"), folder.join("poster.png"));
        RgbaImage::from_pixel(8, 4, Rgba([9; 4])).save(&poster).unwrap();
        let read = |content: &[u8], poster: &Path| {
            std::fs::write(&path, content).unwrap();
            let poster = poster.to_path_buf();
            super::read(&path, SendAs::Video { poster, width: 9, height: 16, duration_ms: 2_999 })
        };
        let refused = read(b"\x1aE\xdf\xa3 a WebM file", &poster).is_err()
            && read(b"\0\0\0\x18ftypmp42", &path).is_err();
        let video = read(b"\0\0\0\x18ftypmp42", &poster);
        let video = video.map(|video| Media { source: Box::new(Cursor::new([])), ..video });
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(refused);
        let video = video.unwrap();
        assert_eq!((video.name.as_str(), video.size), ("video.mp4", 12));
        assert_eq!(video.poster.as_ref().unwrap().kind, Kind::Photo { width: 8, height: 4 });
        let config = config_params(7, 9, false, &video);
        assert_eq!((&config["uploadFeature"], &config["height"]), (&json!(2), &json!(16)));

        let uploaded = Uploaded { url: "U".to_string(), thumb: "TT".to_string() };
        let params = br#"{"duration":2000,"fileSize":12,"isHD":0,"video_height":16,"video_original_height":16,"video_original_width":9,"video_rotation":0,"video_width":9}"#;
        let single = outgoing_media(&video, &uploaded, false).unwrap();
        assert_eq!((single.cmd, single.sub_cmd), (113, 44));
        let mut body = b"\x2c\0\0\0\0\0\0\x01\0U\x02\0TT\0\0\0\0".to_vec();
        body.extend([params.len() as u8, 0]);
        body.extend(params);
        assert_eq!(single.body, body);
    }
}
