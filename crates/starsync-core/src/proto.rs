// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! Messages and frames. Inside TLS every frame is four bytes of length (big
//! endian), one byte of kind and the payload: kind 0 a message in JSON,
//! kind 1 a piece of a file (four bytes with the number of the transfer,
//! then data).

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

/// Version of the messages. Sides with different versions do not talk.
pub const VERSION: u32 = 1;
/// Nothing larger is read: the other side is not trusted with memory.
pub const FRAME_LIMIT: usize = 1 << 20;
/// Data of one piece of a file.
pub const CHUNK_DATA: usize = 60 * 1024;
/// Text of the clipboard beyond this is not sent.
pub const CLIPBOARD_LIMIT: usize = 512 * 1024;

/// The Bluetooth service of StarSync (RFCOMM); the app registers it, the
/// computer looks for it on paired phones.
pub const BLUETOOTH_UUID: &str = "7df55810-8565-4013-8469-5e55af4760ba";

const MESSAGE: u8 = 0;
const CHUNK: u8 = 1;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Message {
    /// The first message of each side.
    Hello {
        v: u32,
        id: String,
        name: String,
        kind: String,
    },
    /// "My user wants to be paired with you." Both sides have to say it.
    Pair,
    /// Ends the trust on both sides.
    Unpair,
    Ping,
    Pong,
    /// Asks the phone to send what it knows: battery, notifications.
    Sync,
    Battery {
        level: u8,
        charging: bool,
    },
    Notification {
        key: String,
        package: String,
        app: String,
        title: String,
        text: String,
        #[serde(default)]
        time: i64,
        #[serde(default)]
        clearable: bool,
        /// A small PNG in Base64.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<String>,
    },
    NotificationGone {
        key: String,
    },
    /// Asks the phone to remove a notification.
    Dismiss {
        key: String,
    },
    Clipboard {
        text: String,
    },
    /// Makes the phone heard, or ends that.
    Ring {
        on: bool,
    },
    Url {
        url: String,
    },
    /// Announces a file; its pieces follow, then `FileEnd`.
    File {
        id: u32,
        name: String,
        size: i64,
    },
    FileEnd {
        id: u32,
        sha256: String,
    },
    FileOk {
        id: u32,
    },
    FileErr {
        id: u32,
        #[serde(default)]
        why: String,
    },
    FileCancel {
        id: u32,
    },
    /// What plays on the computer right now; without a title, nothing.
    Media {
        #[serde(default)]
        player: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        artist: String,
        #[serde(default)]
        playing: bool,
    },
    /// The phone steers what plays: `play_pause`, `next` or `previous`.
    MediaDo {
        action: String,
    },
    /// A message of a newer version; it is passed over.
    #[serde(other)]
    Unknown,
}

/// What a frame carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    Message(Message),
    Chunk { transfer: u32, data: Vec<u8> },
}

impl Frame {
    /// The bytes of the frame as they go over the line.
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        let (kind, head, body): (u8, Vec<u8>, &[u8]);
        let json;
        match self {
            Frame::Message(m) => {
                json = serde_json::to_vec(m).map_err(io::Error::other)?;
                (kind, head, body) = (MESSAGE, Vec::new(), &json);
            }
            Frame::Chunk { transfer, data } => {
                (kind, head, body) = (CHUNK, transfer.to_be_bytes().to_vec(), data);
            }
        }
        let length = 1 + head.len() + body.len();
        if length > FRAME_LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame too large",
            ));
        }
        let mut out = Vec::with_capacity(4 + length);
        out.extend_from_slice(&(length as u32).to_be_bytes());
        out.push(kind);
        out.extend_from_slice(&head);
        out.extend_from_slice(body);
        Ok(out)
    }

    pub fn write(&self, to: &mut impl Write) -> io::Result<()> {
        to.write_all(&self.encode()?)
    }

    /// Takes one frame off the front of `buffer` if it is there whole.
    pub fn take(buffer: &mut Vec<u8>) -> io::Result<Option<Frame>> {
        if buffer.len() < 5 {
            return Ok(None);
        }
        let length = u32::from_be_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
        if !(1..=FRAME_LIMIT).contains(&length) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "frame length"));
        }
        if buffer.len() < 4 + length {
            return Ok(None);
        }
        let frame = Self::decode(buffer[4], &buffer[5..4 + length])?;
        buffer.drain(..4 + length);
        Ok(Some(frame))
    }

    fn decode(kind: u8, body: &[u8]) -> io::Result<Frame> {
        match kind {
            MESSAGE => serde_json::from_slice(body)
                .map(Frame::Message)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
            CHUNK if body.len() >= 4 => Ok(Frame::Chunk {
                transfer: u32::from_be_bytes([body[0], body[1], body[2], body[3]]),
                data: body[4..].to_vec(),
            }),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "frame kind")),
        }
    }

    /// Reads one whole frame; for tests and simple tools.
    pub fn read(from: &mut impl Read) -> io::Result<Frame> {
        let mut head = [0u8; 5];
        from.read_exact(&mut head)?;
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if !(1..=FRAME_LIMIT).contains(&length) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "frame length"));
        }
        let mut body = vec![0u8; length - 1];
        from.read_exact(&mut body)?;
        Self::decode(head[4], &body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_keep_their_shape() {
        let m = Message::Hello {
            v: VERSION,
            id: "a".into(),
            name: "Rechner".into(),
            kind: "desktop".into(),
        };
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(
            json,
            r#"{"t":"hello","v":1,"id":"a","name":"Rechner","kind":"desktop"}"#
        );
        assert_eq!(
            serde_json::to_string(&Message::Pair).unwrap(),
            r#"{"t":"pair"}"#
        );
        let n: Message = serde_json::from_str(
            r#"{"t":"notification","key":"k","package":"p","app":"App","title":"T","text":"x","time":5,"clearable":true}"#,
        )
        .unwrap();
        assert!(matches!(
            n,
            Message::Notification {
                icon: None,
                clearable: true,
                ..
            }
        ));
        let gone: Message = serde_json::from_str(r#"{"t":"notification_gone","key":"k"}"#).unwrap();
        assert_eq!(gone, Message::NotificationGone { key: "k".into() });
    }

    #[test]
    fn what_is_not_known_is_passed_over() {
        let m: Message = serde_json::from_str(r#"{"t":"from_the_future","x":1}"#).unwrap();
        assert_eq!(m, Message::Unknown);
        assert!(serde_json::from_str::<Message>(r#"{"no":"type"}"#).is_err());
    }

    #[test]
    fn frames_come_out_as_they_went_in() {
        let frames = [
            Frame::Message(Message::Clipboard {
                text: "Grüße ⭐".into(),
            }),
            Frame::Chunk {
                transfer: 7,
                data: vec![1, 2, 3],
            },
            Frame::Chunk {
                transfer: u32::MAX,
                data: Vec::new(),
            },
        ];
        let mut line = Vec::new();
        for f in &frames {
            f.write(&mut line).unwrap();
        }
        // Byte by byte, as a slow line would bring them.
        let mut buffer = Vec::new();
        let mut seen = Vec::new();
        for b in &line {
            buffer.push(*b);
            while let Some(f) = Frame::take(&mut buffer).unwrap() {
                seen.push(f);
            }
        }
        assert_eq!(seen, frames);
        assert!(buffer.is_empty());
        let mut reader = &line[..];
        assert_eq!(Frame::read(&mut reader).unwrap(), frames[0]);
    }

    #[test]
    fn frames_out_of_bounds_are_refused() {
        let mut zero = vec![0, 0, 0, 0, 0];
        assert!(Frame::take(&mut zero).is_err());
        let mut huge = vec![0xff, 0xff, 0xff, 0xff, 0];
        assert!(Frame::take(&mut huge).is_err());
        let mut kind = vec![0, 0, 0, 2, 9, 0];
        assert!(Frame::take(&mut kind).is_err());
        let mut short_chunk = vec![0, 0, 0, 3, 1, 0, 0];
        assert!(Frame::take(&mut short_chunk).is_err());
        let mut junk = vec![0, 0, 0, 3, 0, b'{', b'x'];
        assert!(Frame::take(&mut junk).is_err());
        let too_long = Frame::Chunk {
            transfer: 1,
            data: vec![0; FRAME_LIMIT],
        };
        assert!(too_long.encode().is_err());
    }
}
