use crate::cli::OutputFormat;
use crate::commands::expect_response;
use crate::commands::selection::parse_message_id;
use crate::ipc_client::IpcClient;
use crate::output::resolve_format;
use mxr_core::MessageId;
use mxr_protocol::{Request, Response, ResponseData};

pub async fn run(
    message_id: String,
    set: Option<Vec<String>>,
    add: Vec<String>,
    remove: Vec<String>,
    clear: bool,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let id = parse_message_id(&message_id)?;
    let mut client = IpcClient::connect().await?;

    let mutation = if clear {
        Some(Request::SetKeywords {
            message_id: id.clone(),
            add: Vec::new(),
            remove: Vec::new(),
            replace: true,
        })
    } else if let Some(kws) = set {
        Some(Request::SetKeywords {
            message_id: id.clone(),
            add: kws,
            remove: Vec::new(),
            replace: true,
        })
    } else if !add.is_empty() || !remove.is_empty() {
        Some(Request::SetKeywords {
            message_id: id.clone(),
            add,
            remove,
            replace: false,
        })
    } else {
        None
    };

    if let Some(request) = mutation {
        let resp = client.request(request).await?;
        expect_response(resp, |r| match r {
            Response::Ok {
                data: ResponseData::Ack,
            } => Some(()),
            _ => None,
        })?;
    }

    let keywords = fetch_keywords(&mut client, id.clone()).await?;
    render_keywords(&id, &keywords, resolve_format(format))?;
    Ok(())
}

async fn fetch_keywords(client: &mut IpcClient, id: MessageId) -> anyhow::Result<Vec<String>> {
    let resp = client
        .request(Request::GetEnvelope { message_id: id })
        .await?;
    let envelope = expect_response(resp, |r| match r {
        Response::Ok {
            data: ResponseData::Envelope { envelope },
        } => Some(envelope),
        _ => None,
    })?;
    Ok(envelope.keywords.into_iter().collect())
}

fn render_keywords(
    id: &MessageId,
    keywords: &[String],
    format: OutputFormat,
) -> anyhow::Result<()> {
    match format {
        OutputFormat::Json => {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "message_id": id.as_str(),
                    "keywords": keywords,
                }))?
            );
        }
        OutputFormat::Jsonl => {
            println!(
                "{}",
                serde_json::to_string(&serde_json::json!({
                    "message_id": id.as_str(),
                    "keywords": keywords,
                }))?
            );
        }
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record(["message_id", "keyword"])?;
            let id_str = id.as_str();
            for keyword in keywords {
                writer.write_record([id_str.as_str(), keyword.as_str()])?;
            }
            println!("{}", String::from_utf8(writer.into_inner()?)?.trim_end());
        }
        OutputFormat::Ids => {
            for keyword in keywords {
                println!("{keyword}");
            }
        }
        OutputFormat::Table => {
            if keywords.is_empty() {
                println!("No keywords");
            } else {
                for keyword in keywords {
                    println!("{keyword}");
                }
            }
        }
    }
    Ok(())
}
