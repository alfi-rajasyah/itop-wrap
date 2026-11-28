//! Not a Swift port: the real transport against local servers, checking that it gives the
//! URLError codes the Swift client got from URLSession (see `transport.rs`). Loopback only.

use std::sync::Arc;
use std::time::Duration;

use itop_kit::transport::url_error;
use itop_kit::{
    Credentials, HttpRequest, ITopClient, ITopError, ReqwestTransport, RestOperation,
    ServerAddress, Transport,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use wiremock::matchers::{body_string_contains, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn transport() -> Arc<dyn Transport> {
    Arc::new(ReqwestTransport::new().expect("a transport"))
}

fn client(base: &str) -> ITopClient {
    ITopClient::new(
        ServerAddress::new(base).unwrap(),
        Credentials::new("agent", "p&ss=w+rd"),
        transport(),
    )
}

#[tokio::test]
async fn posts_the_form_and_reads_the_answer() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/itop/webservices/rest.php"))
        .and(query_param("version", "1.4"))
        .and(header("content-type", "application/x-www-form-urlencoded"))
        .and(body_string_contains(
            "auth_user=agent&auth_pwd=p%26ss%3Dw%2Brd&json_data=",
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"{"code":0,"message":"","authorized":true}"#),
        )
        .mount(&server)
        .await;

    let c = client(&format!("{}/itop", server.uri()));
    assert_eq!(c.check_credentials().await, Ok(true));
}

#[tokio::test]
async fn a_redirect_on_the_same_server_is_followed() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/itop/webservices/rest.php"))
        .respond_with(
            ResponseTemplate::new(307)
                .insert_header("location", "/itop2/webservices/rest.php?version=1.4"),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/itop2/webservices/rest.php"))
        .and(body_string_contains("auth_pwd="))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"{"code":0,"message":"","authorized":true}"#),
        )
        .expect(1)
        .mount(&server)
        .await;
    let c = client(&format!("{}/itop", server.uri()));
    assert_eq!(c.check_credentials().await, Ok(true));
}

/// The password is in the form body, which a 307/308 re-sends: never to another server.
#[tokio::test]
async fn a_redirect_to_another_server_is_refused_and_the_password_stays_home() {
    let elsewhere = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"code":0}"#))
        .expect(0)
        .mount(&elsewhere)
        .await;
    let server = MockServer::start().await;
    for status in [307, 308] {
        server.reset().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).insert_header(
                "location",
                format!("{}/webservices/rest.php", elsewhere.uri()).as_str(),
            ))
            .mount(&server)
            .await;
        assert_eq!(
            client(&server.uri())
                .send(RestOperation::ListOperations)
                .await,
            Err(ITopError::UnexpectedResponse),
            "HTTP {status}"
        );
    }
    elsewhere.verify().await;
}

/// Pins reqwest's behaviour (not a design choice of this crate): on 301/302/303 on the same
/// server the POST is re-issued as a GET without a body, so the form (and the password) is not
/// re-sent and the answer is whatever the server gives that GET.
#[tokio::test]
async fn a_301_302_or_303_on_the_same_server_becomes_a_bodiless_get() {
    let server = MockServer::start().await;
    for status in [301, 302, 303] {
        server.reset().await;
        Mock::given(method("POST"))
            .and(path("/itop/webservices/rest.php"))
            .respond_with(
                ResponseTemplate::new(status)
                    .insert_header("location", "/itop2/webservices/rest.php?version=1.4"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/itop2/webservices/rest.php"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(r#"{"code":3,"message":"Missing parameter 'json_data'"}"#),
            )
            .mount(&server)
            .await;

        let response = transport()
            .send(HttpRequest {
                method: "POST".into(),
                url: format!("{}/itop/webservices/rest.php?version=1.4", server.uri()),
                headers: vec![(
                    "Content-Type".into(),
                    "application/x-www-form-urlencoded".into(),
                )],
                body: b"auth_user=agent&auth_pwd=secret&json_data=%7B%7D".to_vec(),
            })
            .await
            .expect("the redirect is followed");
        assert_eq!(response.status, 200, "HTTP {status}");

        let received = server.received_requests().await.unwrap_or_default();
        assert_eq!(received.len(), 2, "HTTP {status}");
        let second = &received[1];
        assert_eq!(second.method.as_str(), "GET", "HTTP {status}");
        assert_eq!(second.url.path(), "/itop2/webservices/rest.php");
        assert_eq!(second.url.query(), Some("version=1.4"));
        assert!(
            second.body.is_empty(),
            "HTTP {status}: the form is not re-sent"
        );

        // Through the client, iTop's answer to that GET is what the caller gets.
        assert_eq!(
            client(&format!("{}/itop", server.uri()))
                .send(RestOperation::ListOperations)
                .await
                .map(|_| ()),
            Err(ITopError::Server {
                code: 3,
                message: "Missing parameter 'json_data'".into()
            }),
            "HTTP {status}"
        );
    }
}

/// 301/302/303 to another server are refused like 307/308, before anything is sent there.
#[tokio::test]
async fn a_301_302_or_303_to_another_server_is_refused() {
    let elsewhere = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"code":0}"#))
        .expect(0)
        .mount(&elsewhere)
        .await;
    let server = MockServer::start().await;
    for status in [301, 302, 303] {
        server.reset().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).insert_header(
                "location",
                format!("{}/webservices/rest.php", elsewhere.uri()).as_str(),
            ))
            .mount(&server)
            .await;
        assert_eq!(
            client(&server.uri())
                .send(RestOperation::ListOperations)
                .await,
            Err(ITopError::UnexpectedResponse),
            "HTTP {status}"
        );
    }
    elsewhere.verify().await;
}

#[test]
fn same_server_redirects() {
    use itop_kit::transport::is_same_server_redirect as same;
    let u = |s: &str| url::Url::parse(s).unwrap();
    assert!(same(
        &u("https://itop.example.com/a"),
        &u("https://itop.example.com/b")
    ));
    assert!(same(
        &u("http://itop.example.com/a"),
        &u("https://itop.example.com/a")
    ));
    assert!(same(
        &u("http://itop.example.com:8080/a"),
        &u("https://itop.example.com:8080/a")
    ));
    assert!(!same(
        &u("https://itop.example.com/a"),
        &u("http://itop.example.com/a")
    ));
    assert!(!same(
        &u("https://itop.example.com/a"),
        &u("https://evil.example/a")
    ));
    assert!(!same(
        &u("https://itop.example.com/a"),
        &u("https://itop.example.com:8443/a")
    ));
    assert!(!same(
        &u("http://itop.example.com/a"),
        &u("https://itop.example.com:8443/a")
    ));
}

#[tokio::test]
async fn http_errors_keep_their_status() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    assert_eq!(
        client(&server.uri())
            .send(RestOperation::ListOperations)
            .await,
        Err(ITopError::Http { status: 503 })
    );
}

#[tokio::test]
async fn a_closed_port_cannot_connect() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    assert_eq!(
        client(&format!("http://127.0.0.1:{port}"))
            .send(RestOperation::ListOperations)
            .await,
        Err(ITopError::Transport(url_error::CANNOT_CONNECT_TO_HOST))
    );
}

#[tokio::test]
async fn a_server_that_stops_answering_times_out() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
        .mount(&server)
        .await;
    let quick = reqwest::Client::builder()
        .read_timeout(Duration::from_millis(200))
        .build()
        .unwrap();
    let t = ReqwestTransport::with_client(quick);
    let request = HttpRequest {
        method: "POST".into(),
        url: server.uri(),
        headers: vec![],
        body: vec![],
    };
    assert_eq!(
        t.send(request).await.map_err(|e| e.code),
        Err(url_error::TIMED_OUT)
    );
}

/// A TLS server on loopback with a self-signed certificate for "localhost", which the Mac
/// doesn't trust. It answers one connection, then stops.
async fn self_signed_server() -> u16 {
    use tokio_rustls::rustls::ServerConfig;
    use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tls");
    let cert = CertificateDer::from(std::fs::read(dir.join("self-signed-cert.der")).unwrap());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
        std::fs::read(dir.join("self-signed-key.der")).unwrap(),
    ));
    let config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        if let Ok((socket, _)) = listener.accept().await
            && let Ok(mut tls) = acceptor.accept(socket).await
        {
            let mut buf = [0u8; 1024];
            let _ = tls.read(&mut buf).await;
            let _ = tls
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}")
                .await;
        }
    });
    port
}

#[tokio::test]
async fn a_certificate_the_mac_does_not_trust_is_reported_as_such() {
    let port = self_signed_server().await;
    assert_eq!(
        client(&format!("https://localhost:{port}"))
            .send(RestOperation::ListOperations)
            .await,
        Err(ITopError::UntrustedCertificate)
    );
}
