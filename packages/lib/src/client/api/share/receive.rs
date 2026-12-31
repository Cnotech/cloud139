//! 分享文件使用服务端返回的资源路径，绝不拼接用户输入的展示路径。
use super::{Api, ClientError, E, GENERAL, V, json};
use crate::{
    EntryKind,
    client::api::personal::transfer::DownloadLink,
    execution::{Event, Receipt, Step},
    share::{SaveStatus, SharedEntry},
};
const DOWNLOAD: &str = "/richlifeApp/devapp/IOutLink/dlFromOutLinkV3";
const SAVE: &str = "/richlifeApp/devapp/IBatchOprTask/createOuterLinkBatchOprTask";
const QUERY: &str = "/richlifeApp/devapp/IBatchOprTask/queryBatchOprTaskDetail";

fn required(v: &V) -> Result<&str, ClientError> {
    v.as_str()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| E::ProtocolError.error())
}
impl Api<'_> {
    pub(crate) async fn download(
        &self,
        entry: &SharedEntry,
    ) -> Result<DownloadLink<'_>, ClientError> {
        let path = entry
            .resource
            .as_ref()
            .ok_or_else(|| E::ProtocolError.error())?;
        let body = json!({"dlFromOutLinkReqV3":{
            "account":self.cfg.account,"linkID":entry.link.as_str(),"coIDLst":{"item":[path.as_str()]}
        }});
        let data = self.request(DOWNLOAD, body, false).await?;
        let raw = data["redrUrl"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| data["downloadURL"].as_str())
            .ok_or_else(|| E::ProtocolError.error())?;
        let url = reqwest::Url::parse(raw).map_err(|_| E::ProtocolError.error())?;
        let trusted = url.scheme() == "https"
            && url
                .domain()
                .is_some_and(|s| s.ends_with(".139.com") || s.ends_with(".cmecloud.cn"))
            && url.port().is_none();
        let mock = cfg!(feature = "test-support")
            && self.origin.starts_with("http://127.0.0.1:")
            && url.origin().ascii_serialization() == self.origin;
        if !(trusted || mock) || !url.username().is_empty() || url.password().is_some() {
            return Err(E::ProtocolError.error());
        }
        Ok(DownloadLink::shared(
            &self.http,
            url.into(),
            entry.sha256.clone(),
        ))
    }
    pub(crate) async fn save(
        &self,
        entry: &SharedEntry,
        target: &str,
        name: &str,
        code: bool,
    ) -> Result<String, ClientError> {
        let path = entry
            .resource
            .as_ref()
            .ok_or_else(|| E::ProtocolError.error())?
            .as_str();
        let id = entry.link.as_str();
        let general = self
            .request(
                GENERAL,
                json!({"getOutLinkGeneralReq":{"account":self.cfg.account,"linkID":id}}),
                false,
            )
            .await?;
        let owner =
            required(&general["getOutLinkGeneralResp"]["outLinkGeneral"][0]["ownerUserId"])?;
        let (files, folders) = if entry.kind == EntryKind::Folder {
            (vec![], vec![path])
        } else {
            (vec![path], vec![])
        };
        let body = json!({"createOuterLinkBatchOprTaskReq":{
            "msisdn":self.cfg.account,"ownerAccount":owner,"taskType":1,"linkID":id,"needPassword":code,
            "taskInfo":{"contentInfoList":files,"catalogInfoList":folders,"newCatalogID":target,
                "newCatalogName":name,"linkID":id,"needPassword":code}
        }});
        self.http.execution.emit(Event::Intent(Step::SaveShare))?;
        let data = self.request(SAVE, body, false).await?;
        let task = required(&data["taskID"])?;
        self.http
            .execution
            .emit(Event::Receipt(Receipt::Batch(task.into())))?;
        Ok(task.into())
    }
    pub(crate) async fn query_save(&self, task: &str) -> Result<SaveStatus, ClientError> {
        let data = self
            .request(
                QUERY,
                json!({"queryBatchOprTaskDetailReq":{"msisdn":self.cfg.account,"taskID":task}}),
                false,
            )
            .await?;
        let status = &data["batchOprTask"];
        if required(&status["taskID"])? != task {
            return Err(E::ProtocolError.error());
        }
        match status["taskStatus"].as_i64() {
            Some(0 | 1) => return Ok(SaveStatus::Pending),
            Some(2) => {}
            _ => return Err(E::ProtocolError.error()),
        }
        let mut results = ["contentList", "catalogList"]
            .into_iter()
            .filter_map(|key| data[key]["idRspInfo"].as_array())
            .flatten();
        let item = results.next().ok_or_else(|| E::ProtocolError.error())?;
        if results.next().is_some() {
            return Err(E::ProtocolError.error());
        }
        match required(&item["reason"])? {
            "0000" => Ok(SaveStatus::Saved(required(&item["rstId"])?.into())),
            _ => Ok(SaveStatus::Failed),
        }
    }
}
