//! Authentication: tokens, basic credentials, and the schemes a registry is spoken to with.

use std::cell::RefCell;

use doze_oci::{Credentials, Error, HttpRequest, HttpResponse, Puller, Transport};

use crate::fake::{arm, image, reference, registry, respond, store};

#[test]
fn credentials_go_to_the_token_service_and_only_there() {
    let image = image();
    let mut fake = registry(&image);
    fake.needs_login = true;
    let store = store();
    let anonymous = Puller::new(&fake, &store).pull(
        &reference("reg.example/team/app:1.0"),
        &arm(),
        &mut |_| {},
    );
    assert!(
        matches!(anonymous, Err(Error::Registry { status: 401, .. })),
        "{anonymous:?}"
    );

    let credentials = Credentials {
        username: "user".into(),
        password: "pass".into(),
    };
    fake.log.borrow_mut().clear();
    assert!(
        !format!("{credentials:?}").contains("pass"),
        "a password is never printed"
    );
    Puller::new(&fake, &store)
        .with_credentials(credentials)
        .pull(&reference("reg.example/team/app:1.0"), &arm(), &mut |_| {})
        .unwrap();
    for request in fake.log.borrow().iter() {
        let basic = request.headers.iter().any(|(_, v)| v.starts_with("Basic "));
        assert_eq!(
            basic,
            request.url.starts_with("https://auth.example"),
            "{}",
            request.url
        );
    }
}

#[test]
fn basic_auth_registries_work() {
    let image = image();
    let mut fake = registry(&image);
    fake.basic_only = true;
    let store = store();
    let credentials = Credentials {
        username: "user".into(),
        password: "pass".into(),
    };
    Puller::new(&fake, &store)
        .with_credentials(credentials)
        .pull(&reference("reg.example/team/app:1.0"), &arm(), &mut |_| {})
        .unwrap();
    let anonymous = Puller::new(&fake, &store).pull(
        &reference("reg.example/team/app:1.0"),
        &arm(),
        &mut |_| {},
    );
    assert!(matches!(
        anonymous,
        Err(Error::Registry { status: 401, .. })
    ));
}

#[test]
fn schemes_follow_dockers_rule() {
    struct Spy(RefCell<Vec<String>>);
    impl Transport for Spy {
        fn send(&self, request: &HttpRequest) -> Result<HttpResponse, Error> {
            self.0.borrow_mut().push(request.url.clone());
            Ok(respond(404, &[], b""))
        }
    }
    let spy = Spy(RefCell::new(Vec::new()));
    let store = store();
    let mut puller = Puller::new(&spy, &store).with_plain_http("registry.lan:5000");
    for name in [
        "alpine",
        "localhost:5000/x",
        "127.0.0.1:5000/x",
        "[::1]:5000/x",
        "registry.lan:5000/x",
        "ghcr.io/o/x",
    ] {
        let _ = puller.pull(&reference(name), &arm(), &mut |_| {});
    }
    assert_eq!(
        *spy.0.borrow(),
        [
            "https://registry-1.docker.io/v2/library/alpine/manifests/latest",
            "http://localhost:5000/v2/x/manifests/latest",
            "http://127.0.0.1:5000/v2/x/manifests/latest",
            "http://[::1]:5000/v2/x/manifests/latest",
            "http://registry.lan:5000/v2/x/manifests/latest",
            "https://ghcr.io/v2/o/x/manifests/latest",
        ]
    );
}

#[test]
fn a_token_service_over_plain_http_is_refused() {
    struct Plain;
    impl Transport for Plain {
        fn send(&self, request: &HttpRequest) -> Result<HttpResponse, Error> {
            assert!(
                request.url.starts_with("https://reg.example"),
                "asked {}",
                request.url
            );
            Ok(respond(
                401,
                &[(
                    "WWW-Authenticate",
                    r#"Bearer realm="http://auth.example/token""#,
                )],
                b"",
            ))
        }
    }
    let got = Puller::new(&Plain, &store()).pull(
        &reference("reg.example/team/app:1.0"),
        &arm(),
        &mut |_| {},
    );
    assert!(matches!(got, Err(Error::Transport(_))));
}
