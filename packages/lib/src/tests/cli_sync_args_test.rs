use crate::models::sync_item::{SyncDirection, SyncEndpoint};
use crate::services::sync::paths::{parse_sync_endpoint, sync_direction};

#[test]
fn test_parse_cloud_endpoint_normalizes_path() {
    assert_eq!(
        parse_sync_endpoint("cloud:/remote/docs"),
        SyncEndpoint::Cloud("/remote/docs".to_string())
    );
    assert_eq!(
        parse_sync_endpoint("cloud:remote/docs"),
        SyncEndpoint::Cloud("/remote/docs".to_string())
    );
    assert_eq!(
        parse_sync_endpoint("cloud:"),
        SyncEndpoint::Cloud("/".to_string())
    );
}

#[test]
fn test_parse_local_endpoint_keeps_path() {
    assert_eq!(
        parse_sync_endpoint("./local/docs"),
        SyncEndpoint::Local(std::path::PathBuf::from("./local/docs"))
    );
}

#[test]
fn test_sync_direction_local_to_cloud() {
    let direction = sync_direction(
        &parse_sync_endpoint("./local"),
        &parse_sync_endpoint("cloud:/remote"),
    )
    .unwrap();
    assert_eq!(direction, SyncDirection::LocalToCloud);
}

#[test]
fn test_sync_direction_cloud_to_local() {
    let direction = sync_direction(
        &parse_sync_endpoint("cloud:/remote"),
        &parse_sync_endpoint("./local"),
    )
    .unwrap();
    assert_eq!(direction, SyncDirection::CloudToLocal);
}

#[test]
fn test_sync_direction_rejects_same_kind() {
    let local_err =
        sync_direction(&parse_sync_endpoint("./a"), &parse_sync_endpoint("./b")).unwrap_err();
    assert!(matches!(
        local_err,
        crate::ClientError::InvalidSyncEndpoints { both_remote: false }
    ));

    let cloud_err = sync_direction(
        &parse_sync_endpoint("cloud:/a"),
        &parse_sync_endpoint("cloud:/b"),
    )
    .unwrap_err();
    assert!(matches!(
        cloud_err,
        crate::ClientError::InvalidSyncEndpoints { both_remote: true }
    ));
}
