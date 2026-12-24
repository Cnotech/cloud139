use cloud139::{
    Cloud139, Config,
    sync::{SyncPlan, SyncRequest},
};

fn assert_send<T: Send>(_: T) {}

// 只检查类型，避免向云端发送请求。
#[allow(dead_code)]
fn check(
    client: Cloud139,
    req: SyncRequest,
    plan: SyncPlan,
    config: Config,
    id: &str,
    entry: &cloud139::Entry,
    mut pages: cloud139::ListPages<'_>,
) {
    let cloud = client.personal();
    assert_send(client.quota());
    assert_send(pages.next_page());
    let reference = cloud139::EntryRef::Id(id);
    assert_send(cloud.open_file_with_options(reference, Default::default()));
    assert_send(cloud.open_file(entry));
    assert_send(cloud.download_url(reference));
    assert_send(reference.resolve_id(cloud));
    assert_send(cloud.resolve_id(entry));
    assert_send(cloud.metadata(reference));
    assert_send(cloud.list_pages(entry));
    assert_send(cloud.search("a", reference));
    assert_send(cloud.prepare_remove(reference, Default::default()));
    assert_send(cloud.copy(&[reference, entry.into()], "/dir"));
    assert_send(cloud.list("/"));
    assert_send(cloud.list_pages("/"));
    assert_send(cloud.list_pages_with_options("/", Default::default()));
    assert_send(cloud.metadata("/a"));
    assert_send(cloud.upload_stream("/a", tokio::io::empty(), 0, "", Default::default()));
    assert_send(cloud.open_file("/a"));
    assert_send(cloud.list_recursive("/"));
    assert_send(cloud.download("/a", "a"));
    assert_send(cloud.upload("a", "/"));
    assert_send(cloud.mkdir("/a"));
    assert_send(cloud.mkdir_all("/a"));
    assert_send(cloud.mkdir_all_with_status("/a"));
    assert_send(cloud.remove("/a"));
    assert_send(cloud.list_trash());
    assert_send(cloud.list_trash_with_options(Default::default()));
    assert_send(cloud.restore_from_trash(&[]));
    assert_send(cloud.purge_from_trash(&[]));
    assert_send(cloud.copy(&[], "/b"));
    assert_send(cloud.move_entries(&[], "/b"));
    assert_send(cloud.rename("/a", "b"));
    assert_send(cloud.sync(req));
    assert_send(plan.execute());
    assert_send(cloud139::auth::login(""));
    assert_send(cloud139::auth::refresh_token_if_due(
        &config,
        Default::default(),
    ));
    tokio::spawn(async move { client.personal().open_file("/a").await });
}

#[test]
fn thread_traits() {
    fn shared<T: Send + Sync + Clone>() {}
    shared::<Cloud139>();
    shared::<cloud139::PersonalDrive<'_>>();
    fn copy<T: Copy>() {}
    copy::<cloud139::PersonalDrive<'_>>();
    copy::<cloud139::StorageQuota>();
}

#[test]
fn builder_rejects_zero_timeout() {
    assert!(
        Cloud139::builder(Config::default())
            .read_timeout(std::time::Duration::ZERO)
            .build()
            .is_err()
    );
}
