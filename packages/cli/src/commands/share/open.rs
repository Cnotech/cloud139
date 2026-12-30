use crate::{
    cli::{OutputFormat, Pagination},
    presentation::prompt::share as prompt,
};
use cloud139::{PersonalDrive, share::*};
pub(crate) struct OpenOutput(pub SharedDirectory, pub Pagination);
pub(super) async fn execute(
    drive: PersonalDrive<'_>,
    input: ShareLink,
    path: &str,
    range: SharePage,
    p: Pagination,
    format: OutputFormat,
) -> anyhow::Result<OpenOutput> {
    let interactive = !input.has_code() && format == OutputFormat::Text && prompt::can_prompt();
    let mut link = input.clone();
    loop {
        match drive.open_share(&link, path, range).await {
            Ok(contents) => return Ok(OpenOutput(contents, p)),
            Err(e)
                if interactive
                    && (ShareError::from_error(&e) == Some(ShareError::CodeRequired)
                        || link.has_code()
                            && ShareError::from_error(&e) == Some(ShareError::CodeInvalid)) =>
            {
                let mut retry = link.has_code();
                loop {
                    let answer = prompt::ask(retry)?;
                    if answer.is_empty() {
                        return Err(e.into());
                    }
                    if let Ok(next) = input.with_code(&answer) {
                        link = next;
                        break;
                    }
                    retry = true;
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
}
