use mxr_core::RemoteCapability;
use std::io::IsTerminal;

pub(super) fn can_ask() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

pub(super) fn ask(question: &str, default: bool) -> anyhow::Result<bool> {
    use inquire::InquireError::{OperationCanceled, OperationInterrupted};
    match inquire::Confirm::new(question)
        .with_default(default)
        .prompt()
    {
        Ok(answer) => Ok(answer),
        Err(OperationCanceled | OperationInterrupted) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn host_name(origin: &str) -> &str {
    origin.strip_prefix("https://").unwrap_or(origin)
}

pub(super) fn access(capabilities: &[RemoteCapability]) -> String {
    use RemoteCapability::{MailAi, MailRead, MailSend, MailTriage, RemoteAdmin};
    let has = |capability| capabilities.contains(&capability);
    let mail = if has(MailSend) && has(MailTriage) && has(MailAi) {
        "Full mail access".to_owned()
    } else {
        let extra: Vec<&str> = [
            (MailSend, "send"),
            (MailTriage, "organize"),
            (MailAi, "summaries and writing help"),
        ]
        .into_iter()
        .filter_map(|(capability, words)| has(capability).then_some(words))
        .collect();
        if extra.is_empty() && has(MailRead) {
            "Read only".to_owned()
        } else {
            format!("Read, {}", extra.join(", "))
        }
    };
    if has(RemoteAdmin) {
        format!("{mail}, manages devices")
    } else {
        mail
    }
}

pub(super) fn check_code(challenge: &str) -> String {
    let short: Vec<char> = challenge.chars().take(12).collect();
    short
        .chunks(4)
        .map(|group| group.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn time_left(expires_at: i64) -> String {
    let seconds = (expires_at - chrono::Utc::now().timestamp()).max(0);
    if seconds == 1 {
        "1 second".into()
    } else if seconds < 90 {
        format!("{seconds} seconds")
    } else {
        format!("{} minutes", (seconds + 30) / 60)
    }
}

pub(super) fn day(timestamp: i64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_opt(timestamp, 0)
        .single()
        .map(|time| time.format("%-d %b %Y").to_string())
        .unwrap_or_default()
}
