use cloud139::share::{ShareId, ShareLink, SharePage, validate_directory};
#[test]
fn links_and_codes() {
    for url in [
        "https://caiyun.139.com/w/i/Foo_2",
        "https://yun.139.com/shareweb/#/w/i/Foo_2",
    ] {
        let link = ShareLink::parse(&format!("链接：{url} 提取码：0aBc"), None).unwrap();
        assert!(link.has_code());
        assert!(!format!("{link:?}").contains("Foo"));
        assert!(link.with_code("0000").is_err());
        assert!(ShareLink::parse(&format!("{url} {url}"), None).is_err());
        assert!(ShareLink::parse(&format!("{url} 提取码:0000"), Some("0000")).is_err());
        for code in ["abc", "abcde", "x   ", ""] {
            assert!(ShareLink::parse(url, Some(code)).is_err());
        }
    }
    for url in [
        "http://caiyun.139.com/w/i/id",
        "https://yun.139.com@evil.test/shareweb/#/w/i/q",
        "https://caiyun.139.com.evil.test/w/i/X",
        "https://caiyun.139.com:8443/w/i/X",
        "https://yun.139.com/shareweb/#/w/i/%2f",
        "https://caiyun.139.com/w/i/../X",
        "https://caiyun.139.com/w/i/F?code=abcd",
    ] {
        assert!(ShareLink::parse(url, None).is_err())
    }
    assert!(ShareId::parse("").is_err());
}
#[test]
fn page_and_path_bounds() {
    for (p, n) in [(0, 1), (1, 0), (1, 101), (usize::MAX, 2)] {
        assert!(SharePage::new(p, n).is_err())
    }
    assert!(SharePage::new(2, 100).is_ok());
    for path in ["", "x", "/../x", "/x/..", "//"] {
        assert!(validate_directory(path).is_err())
    }
    assert!(validate_directory("/图 片").is_ok());
}
