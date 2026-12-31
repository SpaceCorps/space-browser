use space_browser_network::*;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
};

struct Fixture {
    origin: String,
    requests: Arc<Mutex<Vec<String>>>,
    task: JoinHandle<()>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}
async fn server(responses: Vec<(Duration, String)>) -> Fixture {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = requests.clone();
    let task = tokio::spawn(async move {
        for (delay, reply) in responses {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buf = [0; 1024];
            loop {
                let n = stream.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
                if request.ends_with(b"\r\n\r\n") || request.len() >= 8192 {
                    break;
                }
            }
            captured
                .lock()
                .unwrap()
                .push(String::from_utf8_lossy(&request).into_owned());
            tokio::time::sleep(delay).await;
            let _ = stream.write_all(reply.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });
    Fixture {
        origin,
        requests,
        task,
    }
}
fn response(status: &str, headers: &str, body: &str) -> (Duration, String) {
    (
        Duration::ZERO,
        format!(
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n{body}",
            body.len()
        ),
    )
}
fn local_scope(f: &Fixture) -> Scope {
    let mut s = Scope::new();
    s.allow_exact_loopback(&f.origin).unwrap();
    s
}
fn limits_for(bytes: usize) -> Limits {
    Limits {
        body_bytes: bytes,
        ..Limits::default()
    }
}

#[tokio::test]
async fn actual_http_fetch_resolves_mime_and_never_sends_fragment_or_credentials() {
    let f = server(vec![response(
        "200 OK",
        "Content-Type: text/html; charset=UTF-8\r\n",
        "<p>Hello</p>",
    )])
    .await;
    assert_eq!(
        fetch(&Scope::new(), &f.origin, Limits::default())
            .await
            .unwrap_err(),
        FetchError::PermissionDenied
    );
    assert!(f.requests.lock().unwrap().is_empty());
    let scope = local_scope(&f);
    let page = fetch(
        &scope,
        &format!("{}/page?x=1#fragment", f.origin),
        Limits::default(),
    )
    .await
    .unwrap();
    assert_eq!(page.status, 200);
    assert_eq!(page.media.kind, ResourceKind::Html);
    assert_eq!(page.media.charset.as_deref(), Some("utf-8"));
    assert_eq!(page.body, b"<p>Hello</p>");
    assert_eq!(page.origin.as_str(), f.origin);
    assert!(page.final_url.fragment().is_none());
    let req = f.requests.lock().unwrap()[0].to_ascii_lowercase();
    assert!(req.starts_with("get /page?x=1 http/"));
    assert!(req.contains("accept-encoding: identity"));
    assert!(!req.contains("authorization:"));
    assert!(!req.contains("cookie:"));
    assert!(!req.contains("referer:"));
    let dbg = format!("{page:?}");
    assert!(!dbg.contains("x=1") && !dbg.contains("<p>Hello"));
}

#[tokio::test]
async fn same_origin_redirect_is_real_and_cross_origin_requires_explicit_grant() {
    let f = server(vec![
        response(
            "302 Found",
            "Location: /next\r\nSet-Cookie: secret=do-not-forward\r\n",
            "",
        ),
        response("200 OK", "Content-Type: text/css\r\n", "body{}"),
    ])
    .await;
    let page = fetch(&local_scope(&f), &f.origin, Limits::default())
        .await
        .unwrap();
    assert_eq!(page.redirect_count, 1);
    assert_eq!(page.final_url.path(), "/next");
    assert_eq!(page.media.kind, ResourceKind::Css);
    let requests = f.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(!requests[1].to_ascii_lowercase().contains("cookie:"));
    drop(requests);
    let to = server(vec![response(
        "200 OK",
        "Content-Type: text/plain\r\n",
        "target",
    )])
    .await;
    let from = server(vec![response(
        "302 Found",
        &format!("Location: {}/target\r\n", to.origin),
        "",
    )])
    .await;
    assert_eq!(
        fetch(&local_scope(&from), &from.origin, Limits::default())
            .await
            .unwrap_err(),
        FetchError::PermissionDenied
    );
    assert!(to.requests.lock().unwrap().is_empty());
    let from2 = server(vec![response(
        "302 Found",
        &format!("Location: {}/target\r\n", to.origin),
        "",
    )])
    .await;
    let mut scope = local_scope(&from2);
    scope.allow_exact_loopback(&to.origin).unwrap();
    let cross = fetch(&scope, &from2.origin, Limits::default())
        .await
        .unwrap();
    assert_eq!(cross.origin.as_str(), to.origin);
    assert_eq!(cross.body, b"target");
    assert!(
        !to.requests.lock().unwrap()[0]
            .to_ascii_lowercase()
            .contains("referer:")
    );
}

#[tokio::test]
async fn redirect_loops_limits_and_privileged_schemes_are_rejected() {
    let f = server(vec![response("302 Found", "Location: /\r\n", "")]).await;
    assert_eq!(
        fetch(&local_scope(&f), &f.origin, Limits::default())
            .await
            .unwrap_err(),
        FetchError::RedirectLoop
    );
    let f = server(vec![response("302 Found", "Location: /next\r\n", "")]).await;
    assert_eq!(
        fetch(
            &local_scope(&f),
            &f.origin,
            Limits {
                redirects: 0,
                ..Limits::default()
            }
        )
        .await
        .unwrap_err(),
        FetchError::RedirectLimit
    );
    let f = server(vec![response(
        "302 Found",
        "Location: file:///private\r\n",
        "",
    )])
    .await;
    assert_eq!(
        fetch(&local_scope(&f), &f.origin, Limits::default())
            .await
            .unwrap_err(),
        FetchError::UnsupportedScheme
    );
    assert_eq!(
        fetch(&Scope::new(), "file:///private", Limits::default())
            .await
            .unwrap_err(),
        FetchError::UnsupportedScheme
    );
    assert_eq!(
        fetch(
            &Scope::new(),
            "http://user:password@example.com/",
            Limits::default()
        )
        .await
        .unwrap_err(),
        FetchError::CredentialsForbidden
    );
}

#[tokio::test]
async fn body_caps_apply_to_declared_and_chunked_payloads() {
    let f = server(vec![response(
        "200 OK",
        "Content-Type: text/plain\r\n",
        "123456789",
    )])
    .await;
    assert_eq!(
        fetch(&local_scope(&f), &f.origin, limits_for(8))
            .await
            .unwrap_err(),
        FetchError::BodyTooLarge
    );
    let f=server(vec![(Duration::ZERO,"HTTP/1.1 200 OK\r\nConnection: close\r\nTransfer-Encoding: chunked\r\nContent-Type: text/plain\r\n\r\n4\r\n1234\r\n5\r\n56789\r\n0\r\n\r\n".into())]).await;
    assert_eq!(
        fetch(&local_scope(&f), &f.origin, limits_for(8))
            .await
            .unwrap_err(),
        FetchError::BodyTooLarge
    );
    let f = server(vec![response(
        "200 OK",
        "Content-Encoding: gzip\r\n",
        "fake",
    )])
    .await;
    assert_eq!(
        fetch(&local_scope(&f), &f.origin, Limits::default())
            .await
            .unwrap_err(),
        FetchError::UnsupportedEncoding
    );
    let f = server(vec![response("200 OK", "", "<html>not sniffed</html>")]).await;
    let page = fetch(&local_scope(&f), &f.origin, Limits::default())
        .await
        .unwrap();
    assert_eq!(page.media.kind, ResourceKind::Download);
    assert!(page.media.essence.is_none());
    let f = server(vec![response(
        "200 OK",
        "Content-Type: text/html\r\nContent-Disposition: attachment\r\n",
        "download",
    )])
    .await;
    assert_eq!(
        fetch(&local_scope(&f), &f.origin, Limits::default())
            .await
            .unwrap()
            .media
            .kind,
        ResourceKind::Download
    );
}

#[tokio::test]
async fn timeout_is_bounded_and_https_never_falls_back_to_plaintext() {
    let f = server(vec![(
        Duration::from_secs(2),
        response("200 OK", "", "late").1,
    )])
    .await;
    let deadline = Duration::from_millis(150);
    let result = fetch(
        &local_scope(&f),
        &f.origin,
        Limits {
            total: deadline,
            connect: deadline,
            read: deadline,
            ..Limits::default()
        },
    )
    .await;
    assert_eq!(result.unwrap_err(), FetchError::Timeout);
    let f = server(vec![response("200 OK", "", "not TLS")]).await;
    let https = f.origin.replacen("http:", "https:", 1);
    let mut scope = Scope::new();
    scope.allow_exact_loopback(&https).unwrap();
    // Plain HTTP on an explicitly HTTPS origin cannot be used as HTTP, even if both grants existed.
    let timeout = Duration::from_millis(400);
    let result = fetch(
        &scope,
        &https,
        Limits {
            total: timeout,
            connect: timeout,
            read: timeout,
            ..Limits::default()
        },
    )
    .await;
    assert!(matches!(
        result,
        Err(FetchError::Transport | FetchError::Timeout)
    ));
}

#[test]
fn public_address_policy_and_exact_scoping() {
    for value in [
        "127.0.0.1",
        "10.0.0.1",
        "172.16.0.1",
        "192.168.1.1",
        "169.254.169.254",
        "100.64.0.1",
        "198.18.0.1",
        "203.0.113.1",
        "0.0.0.0",
        "224.1.1.1",
        "::1",
        "fc00::1",
        "fe80::1",
        "::ffff:127.0.0.1",
        "2001:db8::1",
        "2002:7f00:1::1",
    ] {
        assert!(!is_public_ip(value.parse().unwrap()), "{value}");
    }
    for value in ["8.8.8.8", "1.1.1.1", "2606:4700:4700::1111"] {
        assert!(is_public_ip(value.parse().unwrap()));
    }
    let mut s = Scope::new();
    assert_eq!(
        s.allow_public("http://127.1:1234"),
        Err(FetchError::AddressForbidden)
    );
    assert_eq!(
        s.allow_public("http://localhost:1234"),
        Err(FetchError::AddressForbidden)
    );
    assert_eq!(
        s.allow_exact_loopback("http://192.168.1.1"),
        Err(FetchError::AddressForbidden)
    );
    assert_eq!(
        s.allow_exact_loopback("http://localhost"),
        Err(FetchError::AddressForbidden)
    );
    assert_eq!(
        s.allow_public("https://EXAMPLE.COM:443/path")
            .unwrap()
            .as_str(),
        "https://example.com"
    );
}

#[tokio::test]
async fn real_tls_rejects_untrusted_self_signed_certificate() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("https://{}", listener.local_addr().unwrap());
    let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![cert.cert.der().clone()], key.into())
    .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        match acceptor.accept(stream).await {
            Err(_) => true,
            Ok(mut tls) => {
                let _ = tls
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK",
                    )
                    .await;
                false
            }
        }
    });
    let mut scope = Scope::new();
    scope.allow_exact_loopback(&url).unwrap();
    assert_eq!(
        fetch(&scope, &url, Limits::default()).await.unwrap_err(),
        FetchError::Transport
    );
    assert!(
        tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap()
    );
}
