use crate::models::sync_item::{SyncDirection, SyncEndpoint};
use crate::services::sync::paths::sync_direction;

#[test]
fn test_sync_direction_local_to_cloud() {
    let direction = sync_direction(
        &SyncEndpoint::Local("./local".into()),
        &SyncEndpoint::Cloud("/remote".into()),
    )
    .unwrap();
    assert_eq!(direction, SyncDirection::LocalToCloud);
}

#[test]
fn test_sync_direction_cloud_to_local() {
    let direction = sync_direction(
        &SyncEndpoint::Cloud("/remote".into()),
        &SyncEndpoint::Local("./local".into()),
    )
    .unwrap();
    assert_eq!(direction, SyncDirection::CloudToLocal);
}

#[test]
fn test_sync_direction_rejects_same_kind() {
    let local_err = sync_direction(
        &SyncEndpoint::Local("./a".into()),
        &SyncEndpoint::Local("./b".into()),
    )
    .unwrap_err();
    assert!(matches!(
        local_err,
        crate::ClientError {
            detail: crate::ClientErrorDetail::InvalidSyncEndpoints { both_remote: false },
            ..
        }
    ));

    let cloud_err = sync_direction(
        &SyncEndpoint::Cloud("/a".into()),
        &SyncEndpoint::Cloud("/b".into()),
    )
    .unwrap_err();
    assert!(matches!(
        cloud_err,
        crate::ClientError {
            detail: crate::ClientErrorDetail::InvalidSyncEndpoints { both_remote: true },
            ..
        }
    ));
}
