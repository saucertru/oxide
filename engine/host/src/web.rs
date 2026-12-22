//! Web requests for plugins, on a thread of their own so a slow site keeps nobody waiting.

use std::{io::Read, time::Duration};

use futures::channel::oneshot;

pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    /// The sites a redirect may lead to, besides the one asked. `None` follows no redirect.
    pub redirects: Option<Vec<String>>,
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug)]
pub enum Error {
    BadUrl,
    Timeout,
    TooLarge,
    Network(String),
}

const LONGEST: Duration = Duration::from_secs(30);
const LARGEST: u64 = 32 << 20;
const MOST_REDIRECTS: usize = 5;

/// The site in an `http` or `https` address, in lower case and without a port.
fn site(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?;
    // A name before the site is a way to make an address look like another one.
    let host = if host.contains('@') { return None } else { host.split(':').next()? };
    (!host.is_empty()).then(|| host.to_lowercase())
}

pub async fn fetch(request: Request) -> Result<Response, Error> {
    let (send, receive) = oneshot::channel();
    std::thread::Builder::new()
        .name("oxide-web".into())
        .spawn(move || drop(send.send(fetch_now(request))))
        .map_err(|err| Error::Network(err.to_string()))?;
    receive.await.unwrap_or_else(|_| Err(Error::Network("the request stopped".into())))
}

fn fetch_now(mut request: Request) -> Result<Response, Error> {
    let first = site(&request.url).ok_or(Error::BadUrl)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(LONGEST))
        .max_redirects(0)
        .http_status_as_error(false)
        .tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .build()
        .into();
    for _ in 0..=MOST_REDIRECTS {
        let response = once(&agent, &request)?;
        let to = response.headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("location")).map(|(_, to)| to.clone());
        let (Some(sites), Some(to), 301 | 302 | 303 | 307 | 308) = (&request.redirects, to, response.status) else { return Ok(response) };
        let to = if to.starts_with('/') && !to.starts_with("//") {
            let origin = request.url.split('/').take(3).collect::<Vec<_>>().join("/");
            origin + &to
        } else {
            to
        };
        let Some(next) = site(&to).filter(|next| *next == first || sites.iter().any(|site| site.eq_ignore_ascii_case(next))) else { return Ok(response) };
        if site(&request.url).as_ref() != Some(&next) {
            // What was meant for one site isn't for another.
            request.headers.retain(|(name, _)| !["authorization", "cookie"].iter().any(|secret| name.eq_ignore_ascii_case(secret)));
        }
        if !matches!(response.status, 307 | 308) && request.method != "head" {
            request.method = "get".into();
            request.body = None;
        }
        request.url = to;
    }
    Err(Error::Network("too many redirects".into()))
}

fn once(agent: &ureq::Agent, request: &Request) -> Result<Response, Error> {
    let mut builder = ureq::http::Request::builder().method(request.method.to_uppercase().as_str()).uri(&request.url);
    for (name, value) in &request.headers {
        builder = builder.header(name, value);
    }
    let ready = builder.body(request.body.clone().unwrap_or_default()).map_err(|_| Error::BadUrl)?;
    let answer = if request.body.is_some() {
        agent.run(ready)
    } else {
        agent.run(ready.map(|_| ()))
    };
    let mut answer = answer.map_err(|err| match err {
        ureq::Error::Timeout(_) => Error::Timeout,
        ureq::Error::BadUri(_) => Error::BadUrl,
        err => Error::Network(err.to_string()),
    })?;
    let headers = answer.headers().iter().map(|(name, value)| (name.to_string(), String::from_utf8_lossy(value.as_bytes()).into_owned())).collect();
    let mut body = Vec::new();
    answer.body_mut().as_reader().take(LARGEST + 1).read_to_end(&mut body).map_err(|err| Error::Network(err.to_string()))?;
    if body.len() as u64 > LARGEST {
        return Err(Error::TooLarge);
    }
    Ok(Response { status: answer.status().as_u16(), headers, body })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_address() {
        assert_eq!(site("https://Example.com:443/a?b"), Some("example.com".into()));
        assert_eq!(site("https://discord.com@evil.example/"), None);
        assert_eq!(site("file:///etc/passwd"), None);
    }

    #[test]
    fn follows_redirects_only_where_allowed() {
        use std::{io::Write, net::TcpListener};
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in server.incoming().take(5) {
                let mut stream = stream.unwrap();
                let mut asked = [0; 2048];
                let len = stream.read(&mut asked).unwrap();
                let asked = String::from_utf8_lossy(&asked[..len]);
                let answer = if asked.starts_with("GET /here ") {
                    "HTTP/1.1 302 Found\r\nLocation: /there\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
                } else if asked.starts_with("GET /away ") {
                    format!("HTTP/1.1 302 Found\r\nLocation: http://localhost:{port}/there\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                } else {
                    let secret = if asked.to_lowercase().contains("authorization") { "yes" } else { "no!" };
                    format!("HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\n{secret}")
                };
                stream.write_all(answer.as_bytes()).unwrap();
            }
        });
        let get = |path: &str, redirects: Option<&[&str]>| {
            let answer = futures::executor::block_on(fetch(Request {
                method: "get".into(),
                url: format!("http://127.0.0.1:{port}/{path}"),
                headers: vec![("Authorization".into(), "x".into())],
                body: None,
                redirects: redirects.map(|sites| sites.iter().map(|site| (*site).into()).collect()),
            })).unwrap();
            (answer.status, String::from_utf8(answer.body).unwrap())
        };
        assert_eq!(get("here", Some(&[])), (200, "yes".into()));
        assert_eq!(get("away", None).0, 302);
        // Another site gets nothing meant for the first.
        assert_eq!(get("away", Some(&["localhost"])), (200, "no!".into()));
    }
}
