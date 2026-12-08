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
const DEADLINE: Duration = Duration::from_secs(5);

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
                let value = u32::from(ch);
                press(
                    client,
                    if value <= 0xff {
                        value
                    } else {
                        0x0100_0000 | value
                    },
                )
                .await?;
            }
        }
    }
    client.input(X11Event::FullRefresh).await?;
    encode(frame(client).await?)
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
