//! The sound of a voice call: Opus both ways, and the short buffer that puts what arrives back in order.
//!
//! Nothing here waits: sound that is too late, or more than the buffer holds, is dropped. It never goes
//! to a file or the log.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
};

use opus::{Application, Bitrate, Channels, Decoder, Encoder};
use tokio::sync::mpsc;

use crate::{
    app_core::lock,
    relay::{Srtp, opus_packet},
};

const RATE: u32 = 16_000;
/// 20 ms, the length that zrust offers in `call.rs`.
pub const FRAME: usize = 320;
const BITRATE: i32 = 20_000;
/// The longest packet that Opus allows, 120 ms.
const LONGEST: usize = 6 * FRAME;
const MOST_OPUS_BYTES: usize = 400;

/// What is held before playing starts, so that a packet can come this much later than the one before it.
const READY: usize = 3 * FRAME;
/// More than this is a delay that people notice. Zalo's app has the same limit.
const MOST: usize = 10 * FRAME;
/// How many packets in a row are made up before it is silent.
const MOST_CONCEALED: i64 = 5;
/// About 5 seconds.
const REVIEW_AFTER: u32 = 250;
/// Frames that wait for the relay. More means that the network does not take them.
const OUTGOING: usize = 5;

struct Microphone {
    encoder: Encoder,
    sequence: u16,
    timestamp: u32,
    ssrc: u32,
    outgoing: mpsc::Sender<Vec<u8>>,
}

/// Puts packets back in order and covers the missing ones.
pub struct Speaker {
    decoder: Decoder,
    source: Option<u32>,
    /// By their number, counted on past 65535.
    packets: BTreeMap<i64, Vec<u8>>,
    next: i64,
    /// Samples in each packet, by the last one.
    packet_len: usize,
    is_playing: bool,
    /// Packets made up since the last real one because nothing came.
    waited: i64,
    /// Decoded, and not played yet.
    samples: VecDeque<i16>,
    lowest: usize,
    until_review: u32,
    /// How many packets were made up, for the log.
    pub concealed: u32,
}

impl Speaker {
    fn new() -> Result<Self, opus::Error> {
        Ok(Self {
            decoder: Decoder::new(RATE, Channels::Mono)?,
            source: None,
            packets: BTreeMap::new(),
            next: 0,
            packet_len: FRAME,
            is_playing: false,
            waited: 0,
            samples: VecDeque::with_capacity(LONGEST + FRAME),
            lowest: usize::MAX,
            until_review: REVIEW_AFTER,
            concealed: 0,
        })
    }

    fn held(&self) -> usize {
        self.packets.len() * self.packet_len
    }

    /// `false` if it is not an Opus packet.
    pub fn push(&mut self, source: u32, sequence: u16, opus: &[u8]) -> bool {
        let Ok(packet_len @ 1..=LONGEST) = opus::packet::get_nb_samples(opus, RATE) else { return false };
        if self.source != Some(source) {
            log::info!("Sound from a new source: bytes={}, samples={packet_len}", opus.len());
            self.packets.clear();
            (self.source, self.next, self.is_playing) = (Some(source), sequence.into(), false);
        }
        self.packet_len = packet_len;
        let number = self.next + i64::from(sequence.wrapping_sub(self.next as u16) as i16);
        if number < self.next {
            return true; // too late
        }
        self.packets.entry(number).or_insert_with(|| opus.to_vec());
        if self.held() > MOST {
            while self.held() > READY {
                self.packets.pop_first();
            }
            self.next = *self.packets.keys().next().unwrap_or(&self.next);
        }
        true
    }

    /// Fills `frame`, with silence if there is nothing to play.
    pub fn pull(&mut self, frame: &mut [i16]) {
        while self.samples.len() < frame.len() {
            let mut decoded = [0; LONGEST];
            let len = self.decode_next(&mut decoded);
            self.samples.extend(&decoded[..len]);
        }
        let samples = self.samples.drain(..frame.len());
        frame.iter_mut().zip(samples).for_each(|(to, from)| *to = from);
    }

    /// Writes the next packet to `decoded`, which is all zeros, and returns its length.
    fn decode_next(&mut self, decoded: &mut [i16; LONGEST]) -> usize {
        self.is_playing |= self.held() >= READY;
        if !self.is_playing {
            return FRAME;
        }
        let Some(first) = self.packets.keys().next().copied() else {
            if self.waited == MOST_CONCEALED {
                self.is_playing = false;
                return FRAME;
            }
            self.waited += 1;
            return self.conceal(&[], decoded);
        };
        let missing = first - self.next;
        if missing > 0 && missing <= MOST_CONCEALED && self.waited == 0 {
            self.next += 1;
            // A packet can carry a rough copy of the one before it.
            let copy = if missing == 1 { self.packets[&first].clone() } else { Vec::new() };
            return self.conceal(&copy, decoded);
        }
        self.waited = 0;
        self.next = first + 1;
        let packet = self.packets.remove(&first).unwrap_or_default();
        self.catch_up();
        match self.decoder.decode(&packet, decoded, false) {
            Ok(len) => len,
            Err(_) => self.conceal(&[], decoded),
        }
    }

    fn conceal(&mut self, copy: &[u8], decoded: &mut [i16; LONGEST]) -> usize {
        self.concealed += 1;
        self.decoder.decode(copy, &mut decoded[..self.packet_len], !copy.is_empty()).unwrap_or(FRAME)
    }

    /// Skips a packet when the buffer never ran low, because the two phones' clocks differ and an old
    /// delay would otherwise stay.
    fn catch_up(&mut self) {
        self.lowest = self.lowest.min(self.held());
        self.until_review -= 1;
        if self.until_review == 0 {
            if self.lowest >= READY && let Some((number, _)) = self.packets.pop_first() {
                self.next = number + 1;
            }
            (self.lowest, self.until_review) = (usize::MAX, REVIEW_AFTER);
        }
    }
}

/// The phone's end of the sound, for the threads of its microphone and loudspeaker.
pub struct Sound {
    microphone: Mutex<Microphone>,
    speaker: Arc<Mutex<Speaker>>,
}

/// The relay's end. The call is over when `outgoing` closes, which dropping `Sound` does.
pub struct Media {
    pub outgoing: mpsc::Receiver<Vec<u8>>,
    pub own_ssrc: u32,
    pub speaker: Arc<Mutex<Speaker>>,
    pub seal: Srtp,
    pub open: Srtp,
}

pub fn start((seal, open): (Srtp, Srtp)) -> Result<(Sound, Media), opus::Error> {
    let mut encoder = Encoder::new(RATE, Channels::Mono, Application::Voip)?;
    encoder.set_bitrate(Bitrate::Bits(BITRATE))?;
    let (sender, outgoing) = mpsc::channel(OUTGOING);
    let speaker = Arc::new(Mutex::new(Speaker::new()?));
    // Random, because both directions can have the same key. RFC 3711 wants a first number below 32768.
    let ssrc = rand::random();
    let microphone = Microphone {
        encoder,
        sequence: rand::random::<u16>() >> 1,
        timestamp: rand::random(),
        ssrc,
        outgoing: sender,
    };
    let sound = Sound { microphone: Mutex::new(microphone), speaker: speaker.clone() };
    Ok((sound, Media { outgoing, own_ssrc: ssrc, speaker, seal, open }))
}

impl Sound {
    pub fn speak(&self, frame: &[i16; FRAME]) {
        let mut microphone = lock(&self.microphone);
        let mut opus = [0; MOST_OPUS_BYTES];
        let len = microphone.encoder.encode(frame, &mut opus).unwrap_or_default();
        let packet = opus_packet(microphone.sequence, microphone.timestamp, microphone.ssrc, &opus[..len]);
        // One that is dropped here looks to the other phone like one lost on the way.
        microphone.sequence = microphone.sequence.wrapping_add(1);
        microphone.timestamp = microphone.timestamp.wrapping_add(FRAME as u32);
        let _ = microphone.outgoing.try_send(packet);
    }

    pub fn listen(&self, frame: &mut [i16; FRAME]) {
        lock(&self.speaker).pull(frame);
    }

    /// Ends when the relay task has let go of its `Media`.
    pub fn closed(&self) -> impl Future<Output = ()> + use<> {
        let outgoing = lock(&self.microphone).outgoing.clone();
        async move { outgoing.closed().await }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// 20 ms of a tone of 400 Hz.
    pub fn tone(number: usize) -> [i16; FRAME] {
        std::array::from_fn(|at| {
            let time = (number * FRAME + at) as f32 / RATE as f32;
            ((time * 400.0 * std::f32::consts::TAU).sin() * 8000.0) as i16
        })
    }

    pub fn loudness(frame: &[i16]) -> f64 {
        (frame.iter().map(|&sample| f64::from(sample).powi(2)).sum::<f64>() / frame.len() as f64).sqrt()
    }

    /// Packets of a tone, and the speaker for them.
    fn packets(count: usize) -> (Vec<Vec<u8>>, Speaker) {
        let mut encoder = Encoder::new(RATE, Channels::Mono, Application::Voip).unwrap();
        let packets = (0..count).map(|number| encoder.encode_vec(&tone(number), MOST_OPUS_BYTES).unwrap());
        (packets.collect(), Speaker::new().unwrap())
    }

    fn play(speaker: &mut Speaker) -> f64 {
        let mut frame = [1; FRAME];
        speaker.pull(&mut frame);
        loudness(&frame)
    }

    #[test]
    fn packets_play_in_order_and_lost_ones_are_covered() {
        let (packets, mut speaker) = packets(40);
        // Across the end of the 16-bit numbers, swapped in pairs and all twice.
        let push = |speaker: &mut Speaker, number: usize| {
            speaker.push(7, 65_530_u16.wrapping_add(number as u16), &packets[number]);
        };
        push(&mut speaker, 0);
        assert_eq!(play(&mut speaker), 0.0); // not yet
        for number in [2, 1, 1, 2] {
            push(&mut speaker, number);
        }
        for number in (3..39).step_by(2) {
            for arrived in [number + 1, number, number] {
                // Two are lost.
                if ![10, 21].contains(&arrived) {
                    push(&mut speaker, arrived);
                }
            }
            for _ in 0..2 {
                let loudness = play(&mut speaker);
                assert!(number < 6 || loudness > 2000.0, "{number}: {loudness}");
            }
        }
        assert_eq!(speaker.concealed, 2);
        push(&mut speaker, 5); // much too late
        assert!(speaker.held() <= READY);
    }

    #[test]
    fn it_goes_silent_when_nothing_comes_and_never_holds_much() {
        let (packets, mut speaker) = packets(1);
        let push = |speaker: &mut Speaker, sequence| assert!(speaker.push(7, sequence, &packets[0]));
        for sequence in 0..3 {
            push(&mut speaker, sequence);
        }
        for _ in 0..3 + MOST_CONCEALED {
            play(&mut speaker);
        }
        assert_eq!((play(&mut speaker), play(&mut speaker)), (0.0, 0.0));
        assert_eq!(i64::from(speaker.concealed), MOST_CONCEALED);
        // A long gap is not made up.
        for sequence in 5000..5003 {
            push(&mut speaker, sequence);
        }
        play(&mut speaker);
        assert_eq!((speaker.next, i64::from(speaker.concealed)), (5001, MOST_CONCEALED));

        // Nobody plays them, as before the loudspeaker is ready.
        for sequence in 5003..9000 {
            push(&mut speaker, sequence);
            assert!(speaker.held() <= MOST);
        }
        play(&mut speaker);
        assert!(speaker.next > 8980);

        // Another source starts anew, and neither an empty packet nor a wrong one counts.
        assert!(speaker.push(8, 3, &packets[0]));
        assert!(!speaker.push(8, 4, &[]) && !speaker.push(8, 5, &[0xff; 3]));
        assert_eq!((speaker.packets.len(), speaker.next, speaker.is_playing), (1, 3, false));
    }

    #[test]
    fn an_old_delay_does_not_stay() {
        let (packets, mut speaker) = packets(1);
        for sequence in 0..8 {
            speaker.push(7, sequence, &packets[0]);
        }
        for sequence in 8..8 + 6 * REVIEW_AFTER as u16 {
            play(&mut speaker);
            speaker.push(7, sequence, &packets[0]);
        }
        assert_eq!((speaker.held(), speaker.concealed), (READY, 0));
    }
}
