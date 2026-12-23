// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! H.264 to pictures, through `ffmpeg` as a program of its own: the stream
//! goes into its input, pictures of four bytes per point (blue, green,
//! red, unused) come out of its output.

use std::io::{self, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::Sender;
use std::thread;

/// A decoded picture.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Blue, green, red and an unused byte for every point, row by row.
    pub data: Vec<u8>,
}

pub struct Decoder {
    child: Child,
    input: Option<ChildStdin>,
}

fn program() -> std::ffi::OsString {
    std::env::var_os("STARSYNC_FFMPEG").unwrap_or_else(|| "ffmpeg".into())
}

impl Decoder {
    /// Starts a decoder for pictures of this size; each one is handed to
    /// `to` through `wrap`.
    pub fn start<T: Send + 'static>(
        width: u32,
        height: u32,
        to: Sender<T>,
        wrap: impl Fn(Picture) -> T + Send + 'static,
    ) -> io::Result<Self> {
        let mut child = Command::new(program())
            // No "-fflags nobuffer": with it ffmpeg 7 gives no picture at
            // all for a bare H.264 stream.
            .args([
                "-loglevel",
                "error",
                "-probesize",
                "32",
                "-analyzeduration",
                "0",
            ])
            .args(["-flags", "low_delay", "-f", "h264", "-i", "pipe:0"])
            .args([
                "-f",
                "rawvideo",
                "-pix_fmt",
                "bgra",
                "-fps_mode",
                "passthrough",
                "pipe:1",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut output = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let input = child.stdin.take();
        thread::spawn(move || {
            let size = width as usize * height as usize * 4;
            loop {
                let mut data = vec![0u8; size];
                if output.read_exact(&mut data).is_err()
                    || to
                        .send(wrap(Picture {
                            width,
                            height,
                            data,
                        }))
                        .is_err()
                {
                    return;
                }
            }
        });
        Ok(Self { child, input })
    }

    /// Hands the decoder a piece of the stream.
    pub fn feed(&mut self, data: &[u8]) -> io::Result<()> {
        match &mut self.input {
            Some(i) => i.write_all(data).and_then(|()| i.flush()),
            None => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        self.input = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
