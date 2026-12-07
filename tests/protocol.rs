mod support;

use std::io::Write;
use std::sync::mpsc;
use std::time::Duration;

use support::{Repo, Viewer};
use twig::protocol::{Request, listen, send, socket_path};
use twig::viewer::Msg;

/// A viewer listening on a socket in a fresh directory, and the requests it received.
fn listening() -> (tempfile::TempDir, std::path::PathBuf, twig::protocol::SocketFile, mpsc::Receiver<Request>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v.sock");
    let (tx, rx) = mpsc::channel();
    let guard = listen(&path, tx).unwrap();
    (dir, path, guard, rx)
}

#[test]
fn an_open_request_reaches_the_viewer_and_shows_the_file_at_its_line() {
    let files = Repo::plain();
    files.write("notes.txt", &(1..=40).map(|i| format!("line {i}\n")).collect::<String>());
    let (_dir, path, _guard, rx) = listening();
    let mut v = Viewer::new(30, 11);

    send(&path, &Request::Open { path: files.join("notes.txt"), line: Some(20), diff: false, base: None }).unwrap();
    let req = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    v.send(Msg::Request(req));

    assert_eq!(v.strip(), "notes.txt");
    assert_eq!(v.top(), "17 line 17");
}

#[test]
fn an_open_request_without_a_line_round_trips() {
    let (_dir, path, _guard, rx) = listening();
    let req = Request::Open {
        path: "/tmp/a b/ü.rs".into(),
        line: None,
        diff: true,
        base: support::base_ref(Some("0123abcd")),
    };

    send(&path, &req).unwrap();

    assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), req);
}

#[test]
fn unknown_and_malformed_lines_are_ignored() {
    let (_dir, path, _guard, rx) = listening();

    let mut conn = std::os::unix::net::UnixStream::connect(&path).unwrap();
    conn.write_all(b"{\"type\":\"teleport\",\"to\":\"mars\"}\nnot json\n{\"type\":\"open\"}\n").unwrap();
    conn.write_all(b"{\"type\":\"open\",\"path\":\"/x\",\"line\":3,\"diff\":true}\n").unwrap();
    drop(conn);

    let got = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(
        got,
        Request::Open { path: "/x".into(), line: Some(3), diff: true, base: None },
        "unknown fields are ignored too"
    );
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
}

#[test]
fn the_socket_file_goes_away_with_the_viewer() {
    let (_dir, path, guard, _rx) = listening();
    assert!(path.exists());
    drop(guard);
    assert!(!path.exists());
}

#[test]
fn socket_paths_are_private_short_and_per_pane() {
    let a = socket_path("block:01a24a31-339b-71ff-b23f-aac69e17ad67").unwrap();
    let b = socket_path("block:01a24a31-37e8-79b0-a79a-ed3670fea08c").unwrap();

    assert_ne!(a, b);
    assert!(a.as_os_str().len() < 104, "macOS's limit for socket paths: {}", a.display());
    let mode = std::os::unix::fs::PermissionsExt::mode(&a.parent().unwrap().metadata().unwrap().permissions());
    assert_eq!(mode & 0o777, 0o700);
}

#[test]
fn a_baseline_request_round_trips_and_only_carries_a_hash() {
    let (_dir, path, _guard, rx) = listening();

    send(&path, &Request::Baseline { base: support::base_ref(Some("4f2a9c0e")) }).unwrap();
    send(&path, &Request::Baseline { base: None }).unwrap();
    let mut conn = std::os::unix::net::UnixStream::connect(&path).unwrap();
    conn.write_all(b"{\"type\":\"baseline\",\"base\":{\"commit\":\"--output=/tmp/x\",\"name\":\"x\"}}\n").unwrap();
    drop(conn);

    let got: Vec<Request> = (0..3).map(|_| rx.recv_timeout(Duration::from_secs(2)).unwrap()).collect();
    assert_eq!(
        got,
        [
            Request::Baseline { base: support::base_ref(Some("4f2a9c0e")) },
            Request::Baseline { base: None },
            Request::Baseline { base: None }
        ]
    );
}
