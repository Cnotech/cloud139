use super::{Event, Request};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const MAX_FRAME: usize = 1024 * 1024;
const MAX_MESSAGE: usize = 32 * MAX_FRAME;
pub const VERSION: u16 = 10;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Authenticate {
    pub version: u16,
    pub token: String,
}

// 令牌正确但协议不匹配时只返回支持的协议号。
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum Handshake {
    Incompatible { supported_version: u16 },
    Welcome(Welcome),
}

#[derive(Serialize, Deserialize)]
pub struct Welcome {
    pub instance: String,
    pub session: String,
    pub version: u16,
    pub server_version: semver::Version,
    pub config_path: String,
    pub home_dir: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Command {
    pub epoch: u64,
    pub request: Request,
}

#[derive(Serialize, Deserialize)]
pub struct Update {
    pub epoch: u64,
    pub revision: u64,
    pub event: Event,
}

// 大快照、批次和预览按 UTF-8 边界分帧，接收端在完整校验后才提交给业务层。
#[derive(Serialize, Deserialize)]
struct Chunk<'a> {
    part: std::borrow::Cow<'a, str>,
    more: bool,
}

async fn frame(w: &mut (impl AsyncWrite + Unpin), data: &[u8]) -> Result<()> {
    ensure!(data.len() <= MAX_FRAME, "消息帧过长");
    w.write_u32(data.len() as u32).await?;
    w.write_all(data).await?;
    Ok(())
}
async fn read_frame(r: &mut (impl AsyncRead + Unpin), limit: usize) -> Result<Vec<u8>> {
    let len = r.read_u32().await? as usize;
    ensure!((1..=limit).contains(&len), "消息帧长度无效");
    let mut bytes = vec![0; len];
    r.read_exact(&mut bytes).await?;
    Ok(bytes)
}

pub async fn send(w: &mut (impl AsyncWrite + Unpin), value: &impl Serialize) -> Result<()> {
    let json = serde_json::to_string(value)?;
    ensure!(json.len() <= MAX_MESSAGE, "消息过长，请缩小选择范围");
    if json.len() <= MAX_FRAME {
        return frame(w, json.as_bytes()).await;
    }
    let mut rest = json.as_str();
    while !rest.is_empty() {
        let mut end = rest.len().min(MAX_FRAME / 3);
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        let (part, tail) = rest.split_at(end);
        let chunk = Chunk {
            part: part.into(),
            more: !tail.is_empty(),
        };
        frame(w, &serde_json::to_vec(&chunk)?).await?;
        rest = tail;
    }
    Ok(())
}

pub async fn auth(r: &mut (impl AsyncRead + Unpin)) -> Result<Authenticate> {
    Ok(serde_json::from_slice(&read_frame(r, 16384).await?)?)
}

pub async fn read<T: DeserializeOwned>(r: &mut (impl AsyncRead + Unpin)) -> Result<T> {
    let first = read_frame(r, MAX_FRAME).await?;
    if !first.starts_with(br#"{"part":"#) {
        return Ok(serde_json::from_slice(&first)?);
    }
    let mut chunk: Chunk = serde_json::from_slice(&first)?;
    let mut json = String::new();
    loop {
        ensure!(
            !chunk.part.is_empty() && json.len() + chunk.part.len() <= MAX_MESSAGE,
            "消息块长度无效"
        );
        json.push_str(&chunk.part);
        if !chunk.more {
            break;
        }
        ensure!(chunk.part.len() >= MAX_FRAME / 3 - 3, "消息块过短");
        chunk = serde_json::from_slice(&read_frame(r, MAX_FRAME).await?)?;
    }
    Ok(serde_json::from_str(&json)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requires_explicit_receipts_queries_and_sort_order() {
        use crate::protocol::{Totals, View};
        use serde_json::{from_value, json, to_value};

        let receipt = json!({"Receipt":{"id":"write","message":"已接收"}});
        assert!(from_value::<Event>(receipt).is_err());
        let browse = Request::Browse {
            folders_only: false,
            local_filter: None,
            view: 1,
            query: View::Directory("/".into()),
            page: 1,
            directory_id: None,
            order: Default::default(),
        };
        let mut request = to_value(browse).unwrap();
        request["Browse"].as_object_mut().unwrap().remove("order");
        assert!(from_value::<Request>(request).is_err());
        for field in ["query", "background", "changed_paths"] {
            let mut totals = to_value(Totals::default()).unwrap();
            totals.as_object_mut().unwrap().remove(field);
            assert!(from_value::<Totals>(totals).is_err(), "{field}");
        }
    }

    #[tokio::test]
    async fn round_trip_large_unicode_snapshot() {
        let mut bytes = Vec::new();
        let payload = "目录\\\"".repeat(170000);
        send(&mut bytes, &payload).await.unwrap();
        assert_eq!(
            read::<String>(&mut bytes.as_slice()).await.unwrap(),
            payload
        );
    }
    #[tokio::test]
    async fn rejects_oversized_frames_before_allocating_payload() {
        let header = u32::MAX.to_be_bytes();
        assert!(read::<Command>(&mut header.as_slice()).await.is_err());
        assert!(auth(&mut header.as_slice()).await.is_err());
    }
}
