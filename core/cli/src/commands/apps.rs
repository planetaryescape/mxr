use crate::cli::{AppsAction, CompanionAppArg, OutputFormat};
use crate::commands::daemon_response_error;
use crate::ipc_client::IpcClient;
use crate::output::{print_json, resolve_format};
use mxr_protocol::{
    CompanionAppData, CompanionAppIdData, CompanionAppStateData, Request, Response, ResponseData,
};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(500);

pub async fn run(action: Option<AppsAction>, format: Option<OutputFormat>) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    match action {
        None => show(
            &request(&mut client, Request::ListCompanionApps).await?,
            format,
        ),
        Some(AppsAction::Install { app }) => install(&mut client, id(app), format).await,
    }
}

struct Listed {
    computer: String,
    apps: Vec<CompanionAppData>,
}

impl Listed {
    fn find(&self, id: CompanionAppIdData) -> Option<&CompanionAppData> {
        self.apps.iter().find(|app| app.id == id)
    }
}

const fn id(app: CompanionAppArg) -> CompanionAppIdData {
    match app {
        CompanionAppArg::EmailTodos => CompanionAppIdData::EmailTodos,
        CompanionAppArg::Raycast => CompanionAppIdData::Raycast,
    }
}

const fn argument(app: CompanionAppIdData) -> &'static str {
    match app {
        CompanionAppIdData::EmailTodos => "email-todos",
        CompanionAppIdData::Raycast => "raycast",
    }
}

async fn request(client: &mut IpcClient, request: Request) -> anyhow::Result<Listed> {
    match client.request(request).await? {
        Response::Ok {
            data: ResponseData::CompanionApps { computer, apps },
        } => Ok(Listed { computer, apps }),
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        other => anyhow::bail!("Unexpected apps response: {other:?}"),
    }
}

async fn install(
    client: &mut IpcClient,
    app: CompanionAppIdData,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let listed = request(client, Request::ListCompanionApps).await?;
    if let Some(found) = listed.find(app) {
        if found.state == CompanionAppStateData::Installed {
            return show(&listed, format);
        }
        if let Some(store) = found.store_url.as_deref() {
            eprintln!("Raycast installs this from its own store: {store}");
            open::that(store)?;
            return show(&listed, format);
        }
    }
    let mut listed = request(client, Request::InstallCompanionApp { app }).await?;
    eprintln!("Installing on {}…", listed.computer);
    while listed
        .find(app)
        .is_some_and(|found| found.state == CompanionAppStateData::Installing)
    {
        tokio::time::sleep(POLL).await;
        listed = request(client, Request::ListCompanionApps).await?;
    }
    if let Some((problem, guide)) = listed
        .find(app)
        .and_then(|found| Some((found.problem.as_deref()?, &found.guide_url)))
    {
        anyhow::bail!("{problem}\nGuide: {guide}");
    }
    show(&listed, format)
}

fn show(listed: &Listed, format: Option<OutputFormat>) -> anyhow::Result<()> {
    let format = resolve_format(format);
    if matches!(format, OutputFormat::Json | OutputFormat::Jsonl) {
        return print_json(&listed.apps, format);
    }
    println!("{}", table(listed));
    Ok(())
}

fn table(Listed { computer, apps }: &Listed) -> String {
    if apps.is_empty() {
        return format!("No other mxr app has a build for {computer}, the computer that runs mxr.");
    }
    let rows = apps
        .iter()
        .map(|app| {
            let next = match (&app.state, &app.problem) {
                (CompanionAppStateData::Installed, _) => "Installed".to_string(),
                (CompanionAppStateData::Installing, _) => "Installing".to_string(),
                (_, Some(problem)) => format!("Failed: {problem}\n  Guide: {}", app.guide_url),
                _ => format!("Install: mxr apps install {}", argument(app.id)),
            };
            format!("{}\n  {}\n  {next}", app.name, app.description)
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    format!("Apps for {computer}, the computer that runs mxr\n\n{rows}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(apps: Vec<CompanionAppData>) -> Listed {
        Listed {
            computer: "studio".into(),
            apps,
        }
    }

    fn app(state: CompanionAppStateData, problem: Option<&str>) -> CompanionAppData {
        CompanionAppData {
            id: CompanionAppIdData::EmailTodos,
            name: "Email To-Dos".into(),
            description: "Tasks.".into(),
            state,
            problem: problem.map(Into::into),
            guide_url: "https://example.com".into(),
            store_url: None,
        }
    }

    #[test]
    fn each_app_says_its_state_or_the_next_step() {
        use CompanionAppStateData::{Failed, Installed, NotInstalled};
        for (state, problem, expected) in [
            (Installed, None, "Installed"),
            (NotInstalled, None, "Install: mxr apps install email-todos"),
            (
                Failed,
                Some("Try again."),
                "Failed: Try again.\n  Guide: https://example.com",
            ),
        ] {
            let table = table(&listed(vec![app(state, problem)]));
            assert!(table.starts_with("Apps for studio"));
            assert!(table.ends_with(expected));
        }
        assert!(table(&listed(Vec::new())).contains("for studio"));
    }
}
