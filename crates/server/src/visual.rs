use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{io::ErrorKind, path::Path, process::Stdio, time::Duration};
use tokio::{
    net::UnixStream,
    process::Command,
    time::{sleep, timeout},
};
use vnc::{PixelFormat, VncClient, VncConnector, VncEncoding, VncEvent, X11Event};

pub const WIDTH: u16 = 1280;
pub const HEIGHT: u16 = 800;
const DEADLINE: Duration = Duration::from_secs(10);
const KEY_DELAY: Duration = Duration::from_millis(3);
const SETTLE: Duration = Duration::from_millis(200);
const SHIFT_LEFT: u32 = 0xffe1;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum VisualAction {
    Screenshot,
    Click {
        x: u16,
        y: u16,
    },
    Scroll {
        x: u16,
        y: u16,
        direction: Direction,
    },
    Key {
        key: Key,
    },
    Type {
        text: String,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Up,
    Down,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    Enter,
    Tab,
    Escape,
    Backspace,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
}

impl Key {
    fn keysym(self) -> u32 {
        match self {
            Self::Enter => 0xff0d,
            Self::Tab => 0xff09,
            Self::Escape => 0xff1b,
            Self::Backspace => 0xff08,
            Self::Up => 0xff52,
            Self::Down => 0xff54,
            Self::Left => 0xff51,
            Self::Right => 0xff53,
            Self::PageUp => 0xff55,
            Self::PageDown => 0xff56,
        }
    }
}

impl VisualAction {
    pub fn sends_input(&self) -> bool {
        !matches!(self, Self::Screenshot)
    }

    pub fn validate(&self) -> bool {
        match self {
            Self::Click { x, y } | Self::Scroll { x, y, .. } => *x < WIDTH && *y < HEIGHT,
            Self::Type { text } => text.len() <= 1024 && !text.chars().any(char::is_control),
            _ => true,
        }
    }
}

pub async fn run(display: &str, authority: &Path, action: VisualAction) -> Result<Vec<u8>> {
    let directory = tempfile::Builder::new().prefix("sv-").tempdir()?;
    let socket = directory.path().join("rfb");
    // Each connection can reach only the authenticated X display for this request.
    // RFB has no TCP listener. The private parent directory limits socket access.
    let mut server = Command::new("X0tigervnc")
        .args(["-display", display, "-rfbport", "-1", "-rfbunixpath"])
        .arg(&socket)
        .args([
            "-SecurityTypes",
            "None",
            "-AcceptCutText=0",
            "-SendCutText=0",
            "-AcceptSetDesktopSize=0",
        ])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("XAUTHORITY", authority)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("start private VNC server")?;
    let result = timeout(DEADLINE, async {
        let stream = loop {
            match UnixStream::connect(&socket).await {
                Ok(stream) => break stream,
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::NotFound | ErrorKind::ConnectionRefused
                    ) =>
                {
                    ensure!(server.try_wait()?.is_none(), "private VNC server exited");
                    sleep(Duration::from_millis(20)).await;
                }
                Err(error) => return Err(error.into()),
            }
        };
        let client = VncConnector::new(stream)
            .set_auth_method(async { Err(vnc::VncError::ClientNotRunning) })
            .add_encoding(VncEncoding::Raw)
            .set_pixel_format(PixelFormat::rgba())
            .build()?
            .try_start()
            .await?
            .finish()?;
        let result = interact(&client, action).await;
        let _ = client.close().await;
        result
    })
    .await;
    let _ = server.kill().await;
    result.context("private VNC request timed out")?
}

async fn interact(client: &VncClient, action: VisualAction) -> Result<Vec<u8>> {
    // The connector requests one full frame before returning.
    let initial = frame(client).await?;
    match action {
        VisualAction::Screenshot => return encode(initial),
        VisualAction::Click { x, y } => pointer(client, x, y, 1).await?,
        VisualAction::Scroll { x, y, direction } => {
            pointer(
                client,
                x,
                y,
                match direction {
                    Direction::Up => 8,
                    Direction::Down => 16,
                },
            )
            .await?;
        }
        VisualAction::Key { key } => press(client, key.keysym()).await?,
        VisualAction::Type { text } => {
            for ch in text.chars() {
                type_char(client, ch).await?;
                sleep(KEY_DELAY).await;
            }
        }
    }
    sleep(SETTLE).await;
    client.input(X11Event::FullRefresh).await?;
    encode(frame(client).await?)
}

fn char_keysym(ch: char) -> u32 {
    let value = u32::from(ch);
    if value <= 0xff {
        value
    } else {
        0x0100_0000 | value
    }
}

fn needs_shift(ch: char) -> bool {
    ch.is_ascii_uppercase()
        || matches!(
            ch,
            '~' | '!'
                | '@'
                | '#'
                | '$'
                | '%'
                | '^'
                | '&'
                | '*'
                | '('
                | ')'
                | '_'
                | '+'
                | '{'
                | '}'
                | '|'
                | ':'
                | '"'
                | '<'
                | '>'
                | '?'
        )
}

async fn type_char(client: &VncClient, ch: char) -> Result<()> {
    let shifted = needs_shift(ch);
    if shifted {
        client
            .input(X11Event::KeyEvent((SHIFT_LEFT, true).into()))
            .await?;
    }
    press(client, char_keysym(ch)).await?;
    if shifted {
        client
            .input(X11Event::KeyEvent((SHIFT_LEFT, false).into()))
            .await?;
    }
    Ok(())
}

fn encode(pixels: Vec<u8>) -> Result<Vec<u8>> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, WIDTH.into(), HEIGHT.into());
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header()?.write_image_data(&pixels)?;
    Ok(png)
}

async fn pointer(client: &VncClient, x: u16, y: u16, button: u8) -> Result<()> {
    client
        .input(X11Event::PointerEvent((x, y, 0).into()))
        .await?;
    client
        .input(X11Event::PointerEvent((x, y, button).into()))
        .await?;
    client
        .input(X11Event::PointerEvent((x, y, 0).into()))
        .await?;
    Ok(())
}

async fn press(client: &VncClient, key: u32) -> Result<()> {
    client.input(X11Event::KeyEvent((key, true).into())).await?;
    client
        .input(X11Event::KeyEvent((key, false).into()))
        .await?;
    Ok(())
}

async fn frame(client: &VncClient) -> Result<Vec<u8>> {
    let width = usize::from(WIDTH);
    let height = usize::from(HEIGHT);
    let mut rgb = vec![0; width * height * 3];
    let mut seen = vec![false; width * height];
    let mut missing = seen.len();
    while missing > 0 {
        match client.recv_event().await? {
            VncEvent::SetResolution(screen) => {
                ensure!(
                    screen.width == WIDTH && screen.height == HEIGHT,
                    "unexpected VNC resolution"
                );
            }
            VncEvent::RawImage(rect, rgba) => {
                let x = usize::from(rect.x);
                let y = usize::from(rect.y);
                let w = usize::from(rect.width);
                let h = usize::from(rect.height);
                ensure!(
                    x + w <= width && y + h <= height && rgba.len() == w * h * 4,
                    "invalid VNC rectangle"
                );
                for (row, pixels) in rgba.chunks_exact(w.max(1) * 4).enumerate() {
                    for (column, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                        let index = (y + row) * width + x + column;
                        rgb[index * 3..index * 3 + 3].copy_from_slice(&pixel[..3]);
                        if !std::mem::replace(&mut seen[index], true) {
                            missing -= 1;
                        }
                    }
                }
            }
            VncEvent::Error(error) => anyhow::bail!("VNC frame failed: {error}"),
            _ => {}
        }
    }
    Ok(rgb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::Display;

    #[test]
    fn validates_actions_and_maps_keysyms() {
        assert!(!VisualAction::Screenshot.sends_input());
        assert!(VisualAction::Click { x: 0, y: 0 }.sends_input());
        assert!(VisualAction::Click { x: 1279, y: 799 }.validate());
        assert!(!VisualAction::Click { x: 1280, y: 0 }.validate());
        assert!(
            !VisualAction::Scroll {
                x: 0,
                y: 800,
                direction: Direction::Down,
            }
            .validate()
        );
        assert!(
            VisualAction::Type {
                text: "Alice-42!@: café".into(),
            }
            .validate()
        );
        assert!(
            !VisualAction::Type {
                text: "a\nb".into(),
            }
            .validate()
        );
        assert!(
            !VisualAction::Type {
                text: "a".repeat(1025),
            }
            .validate()
        );

        assert!(needs_shift('A'));
        assert!(needs_shift('@'));
        assert!(needs_shift(':'));
        assert!(!needs_shift('a'));
        assert!(!needs_shift('4'));
        assert!(!needs_shift('-'));
        assert!(!needs_shift('é'));

        assert_eq!(char_keysym('A'), 0x41);
        assert_eq!(char_keysym('é'), 0xe9);
        assert_eq!(char_keysym('€'), 0x0100_20ac);
        assert_eq!(Key::Enter.keysym(), 0xff0d);
        assert_eq!(Key::Tab.keysym(), 0xff09);
        assert_eq!(Key::Escape.keysym(), 0xff1b);
        assert_eq!(Key::Backspace.keysym(), 0xff08);
        assert_eq!(Key::Up.keysym(), 0xff52);
        assert_eq!(Key::Down.keysym(), 0xff54);
        assert_eq!(Key::Left.keysym(), 0xff51);
        assert_eq!(Key::Right.keysym(), 0xff53);
        assert_eq!(Key::PageUp.keysym(), 0xff55);
        assert_eq!(Key::PageDown.keysym(), 0xff56);

        let png = encode(vec![0; usize::from(WIDTH) * usize::from(HEIGHT) * 3]).unwrap();
        let reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        assert_eq!(reader.info().size(), (u32::from(WIDTH), u32::from(HEIGHT)));
    }

    #[tokio::test]
    async fn interact_sends_shift_wrapped_keys_and_hover_before_pointer() -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        async fn run_case(action: VisualAction) -> Result<Vec<(u8, Vec<u8>)>> {
            let (mut server, client_stream) = UnixStream::pair()?;
            let peer = tokio::spawn(async move {
                server.write_all(b"RFB 003.008\n").await?;
                let mut ver = [0u8; 12];
                server.read_exact(&mut ver).await?;
                server.write_all(&[1, 1]).await?;
                let mut sec = [0u8; 1];
                server.read_exact(&mut sec).await?;
                server.write_all(&0u32.to_be_bytes()).await?;
                let mut shared = [0u8; 1];
                server.read_exact(&mut shared).await?;
                let mut init = Vec::with_capacity(24);
                init.extend_from_slice(&WIDTH.to_be_bytes());
                init.extend_from_slice(&HEIGHT.to_be_bytes());
                // 32bpp RGBA pixel format
                init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 0, 8, 16, 0, 0, 0]);
                init.extend_from_slice(&0u32.to_be_bytes());
                server.write_all(&init).await?;

                let mut events = Vec::new();
                let mut tag = [0u8; 1];
                while server.read_exact(&mut tag).await.is_ok() {
                    match tag[0] {
                        0 => {
                            let mut rest = [0u8; 19];
                            server.read_exact(&mut rest).await?;
                        }
                        2 => {
                            let mut hdr = [0u8; 3];
                            server.read_exact(&mut hdr).await?;
                            let count = u16::from_be_bytes([hdr[1], hdr[2]]) as usize;
                            let mut encs = vec![0u8; count * 4];
                            server.read_exact(&mut encs).await?;
                        }
                        3 => {
                            let mut rest = [0u8; 9];
                            server.read_exact(&mut rest).await?;
                            events.push((3, rest.to_vec()));
                            let mut update = Vec::with_capacity(
                                16 + usize::from(WIDTH) * usize::from(HEIGHT) * 4,
                            );
                            update.extend_from_slice(&[0, 0, 0, 1]);
                            update.extend_from_slice(&0u16.to_be_bytes());
                            update.extend_from_slice(&0u16.to_be_bytes());
                            update.extend_from_slice(&WIDTH.to_be_bytes());
                            update.extend_from_slice(&HEIGHT.to_be_bytes());
                            update.extend_from_slice(&0i32.to_be_bytes());
                            update.resize(update.capacity(), 0);
                            server.write_all(&update).await?;
                        }
                        4 => {
                            let mut rest = [0u8; 7];
                            server.read_exact(&mut rest).await?;
                            events.push((4, rest.to_vec()));
                        }
                        5 => {
                            let mut rest = [0u8; 5];
                            server.read_exact(&mut rest).await?;
                            events.push((5, rest.to_vec()));
                        }
                        _ => break,
                    }
                }
                Ok::<_, anyhow::Error>(events)
            });

            let client = VncConnector::new(client_stream)
                .set_auth_method(async { Err(vnc::VncError::ClientNotRunning) })
                .add_encoding(VncEncoding::Raw)
                .set_pixel_format(PixelFormat::rgba())
                .build()?
                .try_start()
                .await?
                .finish()?;
            let png = interact(&client, action).await?;
            let reader = png::Decoder::new(std::io::Cursor::new(png)).read_info()?;
            assert_eq!(reader.info().size(), (u32::from(WIDTH), u32::from(HEIGHT)));
            let _ = client.close().await;
            drop(client);
            peer.await?
        }

        let screenshot_events = run_case(VisualAction::Screenshot).await?;
        assert_eq!(screenshot_events.len(), 1);
        assert_eq!(screenshot_events[0].0, 3);

        let scroll_events = run_case(VisualAction::Scroll {
            x: 10,
            y: 20,
            direction: Direction::Down,
        })
        .await?;
        let scroll_masks: Vec<u8> = scroll_events
            .iter()
            .filter(|(t, _)| *t == 5)
            .map(|(_, b)| b[0])
            .collect();
        assert_eq!(scroll_masks, vec![0, 16, 0]);

        let key_events = run_case(VisualAction::Key { key: Key::Enter }).await?;
        let enter_keys: Vec<(bool, u32)> = key_events
            .iter()
            .filter(|(t, _)| *t == 4)
            .map(|(_, b)| (b[0] != 0, u32::from_be_bytes([b[3], b[4], b[5], b[6]])))
            .collect();
        assert_eq!(enter_keys, vec![(true, 0xff0d), (false, 0xff0d)]);

        let click_events = run_case(VisualAction::Click { x: 10, y: 20 }).await?;
        let ptr_masks: Vec<u8> = click_events
            .iter()
            .filter(|(t, _)| *t == 5)
            .map(|(_, b)| b[0])
            .collect();
        assert_eq!(ptr_masks, vec![0, 1, 0]);
        assert_eq!(click_events.last().map(|(t, _)| *t), Some(3));

        let type_events = run_case(VisualAction::Type { text: "A!".into() }).await?;
        let keys: Vec<(bool, u32)> = type_events
            .iter()
            .filter(|(t, _)| *t == 4)
            .map(|(_, b)| (b[0] != 0, u32::from_be_bytes([b[3], b[4], b[5], b[6]])))
            .collect();
        assert_eq!(
            keys,
            vec![
                (true, SHIFT_LEFT),
                (true, u32::from('A')),
                (false, u32::from('A')),
                (false, SHIFT_LEFT),
                (true, SHIFT_LEFT),
                (true, u32::from('!')),
                (false, u32::from('!')),
                (false, SHIFT_LEFT),
            ]
        );
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires the packaged TigerVNC server and Xvfb"]
    async fn captures_real_frame_and_accepts_input() -> Result<()> {
        let display = Display::start().await?;
        let result = async {
            for action in [
                VisualAction::Screenshot,
                VisualAction::Click { x: 40, y: 50 },
                VisualAction::Scroll {
                    x: 40,
                    y: 50,
                    direction: Direction::Down,
                },
                VisualAction::Key { key: Key::Enter },
                VisualAction::Type {
                    text: "Test".into(),
                },
            ] {
                let png = run(&display.name, &display.authority, action).await?;
                let reader = png::Decoder::new(std::io::Cursor::new(png)).read_info()?;
                assert_eq!(reader.info().size(), (u32::from(WIDTH), u32::from(HEIGHT)));
            }
            Ok(())
        }
        .await;
        display.close().await;
        result
    }
}
