mod download_path_tests {
    use crate::services::download::DownloadOptions;
    use std::path::Path;

    #[test]
    fn test_resolve_local_path_with_directory() {
        let result = DownloadOptions {
            local_path: Some(Path::new("/local/dir/")),
            ..DownloadOptions::default()
        }
        .destination("/remote/path/file.txt")
        .unwrap();
        assert!(result.ends_with("file.txt"));
        assert!(result.starts_with("/local/dir/"));
    }

    #[test]
    fn test_resolve_local_path_no_local_path() {
        let result = DownloadOptions::default()
            .destination("/remote/path/myfile.zip")
            .unwrap();
        assert_eq!(result, Path::new("myfile.zip"));
    }

    #[test]
    fn test_resolve_local_path_explicit_file() {
        let result = DownloadOptions {
            local_path: Some(Path::new("/local/renamed.txt")),
            ..DownloadOptions::default()
        }
        .destination("/remote/path/original.txt")
        .unwrap();
        assert_eq!(result, Path::new("/local/renamed.txt"));
    }

    #[test]
    fn test_resolve_local_path_empty_remote() {
        let result = DownloadOptions::default().destination("").unwrap();
        assert_eq!(result, Path::new("download"));
    }

    #[test]
    fn test_resolve_local_path_basic() {
        let _result = DownloadOptions::default().destination("test.txt").unwrap();
        let _result2 = DownloadOptions::default()
            .destination("folder/test.txt")
            .unwrap();
        let _result3 = DownloadOptions {
            local_path: Some(Path::new("output.txt")),
            ..DownloadOptions::default()
        }
        .destination("test.txt")
        .unwrap();
        let _result4 = DownloadOptions {
            local_path: Some(Path::new("downloads")),
            ..DownloadOptions::default()
        }
        .destination("test.txt")
        .unwrap();
    }
}
