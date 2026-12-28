use super::*;

#[test]
fn only_a_plain_loopback_http_url_with_a_port_is_a_server_address() {
    for (url, want) in [
        ("http://127.0.0.1:7777", "127.0.0.1:7777"),
        ("http://127.0.0.1:7777/", "127.0.0.1:7777"),
        ("http://localhost:80", "127.0.0.1:80"),
        ("http://[::1]:9", "[::1]:9"),
    ] {
        assert_eq!(parse_url(url).unwrap().to_string(), want, "{url}");
    }
    for url in [
        "https://127.0.0.1:1",
        "127.0.0.1:1",
        "http://127.0.0.2:1",
        "http://127.0.0.1",
        "http://127.0.0.1:",
        "http://127.0.0.1:0",
        "http://127.0.0.1:65536",
        "http://127.0.0.1:+1",
        "http://127.0.0.1:1/x",
        "http://a@127.0.0.1:1",
        "http://localhost.evil.test:1",
        "http://[::ffff:127.0.0.1]:1",
        "http://[::1:1",
        "http://0.0.0.0:1",
        "",
    ] {
        assert!(parse_url(url).is_err(), "{url}");
    }
}

#[test]
fn a_header_value_is_visible_ascii_without_spaces() {
    assert!(header_safe("w-1") && header_safe("a1b2.c3_d4"));
    for bad in ["", "a b", "a\r\nb", "a\nb", "a\0b", "é"] {
        assert!(!header_safe(bad), "{bad:?}");
    }
}

#[test]
fn a_line_ends_at_a_newline_and_an_unfinished_line_is_not_one() {
    let mut r = io::Cursor::new(b"data: x\r\n\nrest".to_vec());
    assert_eq!(read_line(&mut r).unwrap().as_deref(), Some("data: x"));
    assert_eq!(read_line(&mut r).unwrap().as_deref(), Some(""));
    assert_eq!(read_line(&mut r).unwrap(), None);
}
