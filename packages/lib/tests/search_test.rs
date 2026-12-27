use cloud139::{ClientError, Cloud139, Config, search::SearchOptions};

#[tokio::test]
async fn search_validates_parameters_before_route_lookup() {
    let client = Cloud139::new(Config::default()).unwrap();
    let cloud = client.personal();
    let mut options = SearchOptions::default();
    assert_eq!((options.page, options.page_size), (1, 100));
    assert!(matches!(
        cloud.search("  ", "/").await,
        Err(ClientError {
            detail: cloud139::ClientErrorDetail::InvalidInput(_),
            ..
        })
    ));
    assert!(options.validate("name", "/bad?").is_err());
    options.page_size = 0;
    assert!(matches!(
        cloud.search_with_options("a", "/", options).await,
        Err(ClientError {
            detail: cloud139::ClientErrorDetail::InvalidPagination,
            ..
        })
    ));
    options.page_size = 101;
    assert!(options.validate("a", "/").is_err());
    options.page_size = 2;
    options.page = i32::MAX;
    assert!(options.validate("a", "/").is_err());
    options.page_size = 1;
    assert!(options.validate("a", "/").is_ok());
}
