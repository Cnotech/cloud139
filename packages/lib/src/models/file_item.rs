//! 路径列表返回的文件与目录类型。

/// 列表条目的类型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Folder,
}

/// 列表中单个云端文件或目录的元数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileItem {
    pub name: String,
    pub kind: EntryKind,
    pub size: i64,
    pub modified: String,
    pub content_hash: Option<String>,
    pub content_hash_algorithm: Option<String>,
    /// 缩略图直链，优先 `Large` 尺寸，其次 `Small`，最后取任意非空地址。预签名 URL
    /// 有时效，过期后重新列目录即可获取新的；目录条目没有缩略图，恒为 `None`。
    pub thumbnail_url: Option<String>,
}
