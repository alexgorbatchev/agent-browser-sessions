//! Chromium sends all web requests through this loopback proxy. Each HTTPS tunnel
//! uses a previously checked socket address, including after a DNS change.
use std::{
    io,
    net::{IpAddr, SocketAddr},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream, lookup_host},
    time::timeout,
};
use url::Url;

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, c, _] = v.octets();
            !matches!(a, 0 | 10 | 127 | 224..=255)
                && !(a == 100 && (64..=127).contains(&b))
                && !(a == 169 && b == 254)
                && !(a == 172 && (16..=31).contains(&b))
                && !(a == 192 && (b == 168 || b == 0 || (b == 88 && c == 99)))
                && !(a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100)))
                && !(a == 203 && b == 0 && c == 113)
        }
        IpAddr::V6(v) => {
            let s = v.segments();
            (s[0] & 0xe000) == 0x2000
                && s[0] != 0x2002
                && !(s[0] == 0x2001 && (s[1] < 0x0200 || s[1] == 0x0db8))
        }
    }
}

pub fn website(raw: &str) -> Result<Url, &'static str> {
    let u = Url::parse(raw).map_err(|_| "invalid URL")?;
    if u.scheme() != "https"
        || u.port_or_known_default() != Some(443)
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return Err("use a public HTTPS URL on port 443 without embedded credentials");
    }
    match u.host() {
        Some(url::Host::Domain(h))
            if h.contains('.')
                && !h.ends_with(".localhost")
                && !h.ends_with(".local")
                && !h.ends_with('.') =>
        {
            Ok(u)
        }
        Some(url::Host::Ipv4(ip)) if public_ip(ip.into()) => Ok(u),
        Some(url::Host::Ipv6(ip)) if public_ip(ip.into()) => Ok(u),
        _ => Err("use a public HTTPS site"),
    }
}

async fn tunnel(mut client: TcpStream) -> io::Result<()> {
    let forbidden = || io::Error::new(io::ErrorKind::PermissionDenied, "invalid proxy request");
    let (host, port) = timeout(Duration::from_secs(8), async {
        let mut reader = BufReader::new(&mut client);
        let mut buf = Vec::new();
        // Bound both incomplete lines and the total header size.
        loop {
            let part = reader.fill_buf().await?;
            if part.is_empty() {
                return Err(forbidden());
            }
            let end = part
                .iter()
                .position(|b| *b == b'\n')
                .map(|n| n + 1)
                .unwrap_or(part.len());
            if buf.len() + end > 8192 {
                return Err(forbidden());
            }
            buf.extend_from_slice(&part[..end]);
            reader.consume(end);
            if buf.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let line = std::str::from_utf8(&buf)
            .map_err(|_| forbidden())?
            .lines()
            .next()
            .ok_or_else(forbidden)?;
        let mut fields = line.split_whitespace();
        if fields.next() != Some("CONNECT") {
            return Err(forbidden());
        }
        let target = fields.next().ok_or_else(forbidden)?;
        if target.contains(['/', '@', '?', '#']) || !target.ends_with(":443") {
            return Err(forbidden());
        }
        let site = website(&format!("https://{target}/")).map_err(|_| forbidden())?;
        Ok((
            site.host_str()
                .unwrap_or_default()
                .trim_matches(['[', ']'])
                .to_owned(),
            443u16,
        ))
    })
    .await??;
    let remote = timeout(Duration::from_secs(10), async {
        let addrs: Vec<_> = lookup_host((host.as_str(), port)).await?.collect();
        if addrs.is_empty() || addrs.iter().any(|a| !public_ip(a.ip())) {
            return Err(forbidden());
        }
        TcpStream::connect(&addrs[..]).await
    })
    .await??;
    let mut remote = remote;
    client
        .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
        .await?;
    tokio::io::copy_bidirectional(&mut client, &mut remote).await?;
    Ok(())
}
pub async fn start() -> io::Result<SocketAddr> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let _ = tunnel(stream).await;
            });
        }
    });
    Ok(addr)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn proxy_rejects_non_tls_and_non_public_requests() {
        use tokio::io::AsyncReadExt;
        let address = start().await.unwrap();
        for request in [
            "GET / HTTP/1.1\r\n\r\n",
            "CONNECT example.org:80 HTTP/1.1\r\n\r\n",
            "CONNECT localhost:443 HTTP/1.1\r\n\r\n",
            "CONNECT 127.0.0.1:443 HTTP/1.1\r\n\r\n",
            "CONNECT no-address.invalid:443 HTTP/1.1\r\n\r\n",
        ] {
            let mut client = TcpStream::connect(address).await.unwrap();
            client.write_all(request.as_bytes()).await.unwrap();
            let mut response = Vec::new();
            client.read_to_end(&mut response).await.unwrap();
            assert!(response.is_empty(), "proxy opened an invalid tunnel");
        }
    }

    #[test]
    fn blocks_private_and_special_destinations() {
        for ip in [
            "10.3.2.1",
            "127.0.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "::1",
            "::ffff:10.0.0.2",
            "2002:a00:0001::",
            "fc00::1",
        ] {
            assert!(!public_ip(ip.parse().unwrap()), "{ip}");
        }
        assert!(public_ip("8.8.8.8".parse().unwrap()));
        assert!(public_ip("2606:4700:4700::1111".parse().unwrap()));
        for url in [
            "file:///tmp",
            "https://localhost",
            "http://example.com",
            "https://a@example.com",
            "https://example.com:444",
            "https://[::1]",
            "https://10.0.0.2",
        ] {
            assert!(website(url).is_err(), "{url}");
        }
    }
}
