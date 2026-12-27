use serde::Deserialize;

use super::common::BaseResp;
use crate::error::ClientError;

/// 上传请求和分片读取共用的布局。
#[derive(Clone, Copy)]
pub(crate) struct UploadLayout {
    file_size: i64,
    part_size: i64,
    part_count: i64,
}

impl UploadLayout {
    pub(crate) fn new(file_size: i64, part_size: i64) -> Result<Self, ClientError> {
        if file_size < 0 || part_size <= 0 {
            return Err(ClientError::new(crate::ClientErrorDetail::Api(
                "文件大小必须非负，上传分片大小必须大于 0".into(),
            )));
        }
        // 个人云创建空文件时也要求声明一个零长度分片。
        let part_count = (file_size / part_size + i64::from(file_size % part_size != 0)).max(1);
        if part_count > i32::MAX as i64 {
            return Err(ClientError::new(crate::ClientErrorDetail::Api(
                "上传分片数量超出协议范围".into(),
            )));
        }
        Ok(Self {
            file_size,
            part_size,
            part_count,
        })
    }

    pub(crate) fn file_size(self) -> i64 {
        self.file_size
    }

    pub(crate) fn part_count(self) -> i64 {
        self.part_count
    }

    pub(crate) fn part_offset_and_size(self, index: i64) -> (i64, i64) {
        let offset = index * self.part_size;
        (offset, self.part_size.min(self.file_size - offset))
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct PersonalUploadResp {
    #[serde(flatten)]
    pub base: BaseResp,
    #[serde(default)]
    pub data: Option<PersonalUploadData>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PersonalUploadData {
    #[serde(rename = "fileId", default)]
    pub file_id: Option<String>,
    #[serde(rename = "fileName", default)]
    pub file_name: Option<String>,
    #[serde(rename = "partInfos", default)]
    pub part_infos: Option<Vec<PersonalPartInfo>>,
    #[serde(default)]
    pub exist: Option<bool>,
    #[serde(rename = "rapidUpload", default)]
    pub rapid_upload: Option<bool>,
    #[serde(rename = "uploadId", default)]
    pub upload_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PersonalPartInfo {
    pub part_number: i32,
    #[serde(rename = "uploadUrl")]
    pub upload_url: String,
}

#[cfg(test)]
mod tests {
    use super::UploadLayout;

    #[test]
    fn empty_file_has_one_zero_length_part() {
        let empty = UploadLayout::new(0, 100).unwrap();
        assert_eq!(empty.part_count(), 1);
        assert_eq!(empty.part_offset_and_size(0), (0, 0));
    }

    #[test]
    fn part_count_handles_large_sizes_and_rejects_invalid_layouts() {
        assert_eq!(
            UploadLayout::new(i64::MAX, i64::MAX).unwrap().part_count(),
            1
        );
        assert_eq!(UploadLayout::new(101, 100).unwrap().part_count(), 2);
        for (size, part) in [(1, 0), (1, -1), (-1, 100), (i64::MAX, 1)] {
            assert!(UploadLayout::new(size, part).is_err());
        }
    }
}
