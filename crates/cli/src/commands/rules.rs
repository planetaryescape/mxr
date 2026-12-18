#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "tests use unwrap for direct fixture failures"
    )
)]

use crate::cli::{OutputFormat, RulesAction};
use crate::commands::daemon_response_error;
use crate::ipc_client::IpcClient;
use crate::output::{jsonl, resolve_format};
use mxr_protocol::*;
use mxr_rules::{Conditions, FieldCondition, Rule, RuleAction, RuleId, StringMatch};
use mxr_search::ast::{FilterKind, QueryField, QueryNode, SizeOp};
use mxr_search::parse_query;

fn parse_actions(value: &str) -> anyhow::Result<Vec<RuleAction>> {
    let actions = mxr_rules::action::parse_action_list(value)?
        .iter()
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .map(parse_action)
        .collect::<anyhow::Result<Vec<_>>>()?;
    if actions.is_empty() {
        anyhow::bail!("rule action list is empty");
    }
    Ok(actions)
}

fn parse_action(value: &str) -> anyhow::Result<RuleAction> {
    let trimmed = value.trim();
    let lower = trimmed.to_ascii_lowercase();
    if let Some(id) = value.trim().strip_prefix("add-category:") {
        return Ok(RuleAction::AddCategory {
            category_id: id
                .trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("category action requires a category ID"))?,
        });
    }
    if let Some(id) = value.trim().strip_prefix("remove-category:") {
        return Ok(RuleAction::RemoveCategory {
            category_id: id
                .trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("category action requires a category ID"))?,
        });
    }
    if let Some(value) = strip_action_prefix(trimmed, "treatment:") {
        let mode = value;
        let treatment = match ModeKindData::parse(mode) {
            Some(ModeKindData::Messages) => mxr_rules::Treatment::Messages,
            Some(ModeKindData::Updates) => mxr_rules::Treatment::Updates,
            Some(ModeKindData::Reading) => mxr_rules::Treatment::Reading,
            _ => {
                anyhow::bail!("Invalid treatment: {mode}; choose messages, notices or newsletters");
            }
        };
        return Ok(RuleAction::SetTreatment { treatment });
    }
    if lower == "archive" {
        return Ok(RuleAction::Archive);
    }
    if lower == "trash" {
        return Ok(RuleAction::Trash);
    }
    if lower == "star" {
        return Ok(RuleAction::Star);
    }
    if matches!(lower.as_str(), "mark-read" | "read") {
        return Ok(RuleAction::MarkRead);
    }
    if matches!(lower.as_str(), "mark-unread" | "unread") {
        return Ok(RuleAction::MarkUnread);
    }
    if lower == "spam" {
        return Ok(RuleAction::Spam);
    }
    if let Some(label) = strip_action_prefix(trimmed, "move:") {
        let label = label.trim();
        if label.is_empty() {
            anyhow::bail!("move action requires a label");
        }
        return Ok(RuleAction::Move {
            label: label.to_string(),
        });
    }
    if let Some(label) = strip_action_prefix(trimmed, "add-label:")
        .or_else(|| strip_action_prefix(trimmed, "label:"))
    {
        let label = label.trim();
        if label.is_empty() {
            anyhow::bail!("label action requires a label");
        }
        return Ok(RuleAction::AddLabel {
            label: label.to_string(),
        });
    }
    if let Some(label) = strip_action_prefix(trimmed, "remove-label:")
        .or_else(|| strip_action_prefix(trimmed, "unlabel:"))
    {
        let label = label.trim();
        if label.is_empty() {
            anyhow::bail!("remove-label action requires a label");
        }
        return Ok(RuleAction::RemoveLabel {
            label: label.to_string(),
        });
    }
    if let Some(command) = strip_action_prefix(trimmed, "shell:") {
        let command = command.trim();
        if command.is_empty() {
            anyhow::bail!("shell action requires a command");
        }
        return Ok(RuleAction::ShellHook {
            command: command.to_string(),
        });
    }
    anyhow::bail!("Unsupported action: {value}")
}

fn strip_action_prefix<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    value
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        .then(|| &value[prefix.len()..])
}

fn query_to_conditions(node: QueryNode) -> anyhow::Result<Conditions> {
    Ok(match node {
        QueryNode::And(left, right) => Conditions::And {
            conditions: vec![query_to_conditions(*left)?, query_to_conditions(*right)?],
        },
        QueryNode::Or(left, right) => Conditions::Or {
            conditions: vec![query_to_conditions(*left)?, query_to_conditions(*right)?],
        },
        QueryNode::Not(node) => Conditions::Not {
            condition: Box::new(query_to_conditions(*node)?),
        },
        QueryNode::Field { field, value } => Conditions::Field(match field {
            QueryField::From => FieldCondition::From {
                pattern: StringMatch::Contains(value),
            },
            QueryField::To => FieldCondition::To {
                pattern: StringMatch::Contains(value),
            },
            QueryField::Cc => FieldCondition::Cc {
                pattern: StringMatch::Contains(value),
            },
            QueryField::Subject => FieldCondition::Subject {
                pattern: StringMatch::Contains(value),
            },
            QueryField::Body => FieldCondition::BodyContains {
                pattern: StringMatch::Contains(value),
            },
            QueryField::Bcc
            | QueryField::Filename
            | QueryField::List
            | QueryField::DeliveredTo
            | QueryField::Rfc822MsgId => {
                anyhow::bail!("field is not supported in rules conditions yet")
            }
            _ => anyhow::bail!("unknown field is not supported in rules conditions yet"),
        }),
        QueryNode::Label(label) => Conditions::Field(FieldCondition::HasLabel { label }),
        QueryNode::Filter(FilterKind::Unread) => Conditions::Field(FieldCondition::IsUnread),
        QueryNode::Filter(FilterKind::Starred) => Conditions::Field(FieldCondition::IsStarred),
        QueryNode::Filter(FilterKind::HasAttachment) => {
            Conditions::Field(FieldCondition::HasAttachment)
        }
        QueryNode::Filter(FilterKind::Read) => Conditions::Not {
            condition: Box::new(Conditions::Field(FieldCondition::IsUnread)),
        },
        QueryNode::Filter(FilterKind::Draft) => Conditions::Field(FieldCondition::HasLabel {
            label: "DRAFT".to_string(),
        }),
        QueryNode::Filter(FilterKind::Sent) => Conditions::Field(FieldCondition::HasLabel {
            label: "SENT".to_string(),
        }),
        QueryNode::Filter(FilterKind::Trash) => Conditions::Field(FieldCondition::HasLabel {
            label: "TRASH".to_string(),
        }),
        QueryNode::Filter(FilterKind::Spam) => Conditions::Field(FieldCondition::HasLabel {
            label: "SPAM".to_string(),
        }),
        QueryNode::Filter(FilterKind::Inbox) => Conditions::Field(FieldCondition::HasLabel {
            label: "INBOX".to_string(),
        }),
        QueryNode::Filter(FilterKind::Archived) => Conditions::Field(FieldCondition::HasLabel {
            label: "ARCHIVE".to_string(),
        }),
        QueryNode::Filter(FilterKind::HasLink) => Conditions::Field(FieldCondition::LinkDensity {
            match_kind: mxr_rules::LinkDensityMatch::Any,
        }),
        QueryNode::Filter(FilterKind::HasLinkHeavy) => {
            Conditions::Field(FieldCondition::LinkDensity {
                match_kind: mxr_rules::LinkDensityMatch::Heavy,
            })
        }
        QueryNode::Filter(FilterKind::NoLinks) => Conditions::Field(FieldCondition::LinkDensity {
            match_kind: mxr_rules::LinkDensityMatch::None,
        }),
        QueryNode::Filter(
            FilterKind::Answered
            | FilterKind::Anywhere
            | FilterKind::HasUserLabels
            | FilterKind::NoUserLabels
            | FilterKind::HasCalendar
            | FilterKind::HasDrive
            | FilterKind::HasDocument
            | FilterKind::HasSpreadsheet
            | FilterKind::HasPresentation
            | FilterKind::HasYoutube
            | FilterKind::HasInlineImage,
        ) => {
            anyhow::bail!("this search filter is not supported in rules conditions yet")
        }
        QueryNode::Filter(FilterKind::Custom(_)) => {
            anyhow::bail!("custom search filters are not supported in rules conditions yet")
        }
        QueryNode::Text(value) | QueryNode::Phrase(value) => {
            Conditions::Field(FieldCondition::BodyContains {
                pattern: StringMatch::Contains(value),
            })
        }
        QueryNode::DateRange { bound, date } => {
            let date = match date {
                mxr_search::ast::DateValue::Specific(date) => {
                    chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(
                        date.and_hms_opt(0, 0, 0)
                            .expect("midnight should always be a valid time"),
                        chrono::Utc,
                    )
                }
                _ => anyhow::bail!("Relative dates are not supported in rules add yet"),
            };
            match bound {
                mxr_search::ast::DateBound::After => {
                    Conditions::unless(FieldCondition::DateBefore { date })
                }
                mxr_search::ast::DateBound::Before => {
                    Conditions::Field(FieldCondition::DateBefore { date })
                }
                mxr_search::ast::DateBound::Exact => Conditions::And {
                    conditions: vec![
                        Conditions::unless(FieldCondition::DateBefore { date }),
                        Conditions::Field(FieldCondition::DateBefore {
                            date: date
                                .checked_add_signed(chrono::Duration::days(1))
                                .ok_or_else(|| anyhow::anyhow!("date is out of range"))?,
                        }),
                    ],
                },
                _ => anyhow::bail!("unknown date bound is not supported in rules conditions yet"),
            }
        }
        QueryNode::Size { op, bytes } => match op {
            SizeOp::GreaterThan => Conditions::Field(FieldCondition::SizeGreaterThan { bytes }),
            SizeOp::GreaterThanOrEqual => {
                Conditions::unless(FieldCondition::SizeLessThan { bytes })
            }
            SizeOp::LessThan => Conditions::Field(FieldCondition::SizeLessThan { bytes }),
            SizeOp::LessThanOrEqual => {
                Conditions::unless(FieldCondition::SizeGreaterThan { bytes })
            }
            SizeOp::Equal => Conditions::And {
                conditions: vec![
                    Conditions::unless(FieldCondition::SizeLessThan { bytes }),
                    Conditions::unless(FieldCondition::SizeGreaterThan { bytes }),
                ],
            },
            _ => anyhow::bail!("unknown size op is not supported in rules conditions yet"),
        },
        QueryNode::Near { .. } => {
            anyhow::bail!("AROUND is not supported in rules conditions yet")
        }
        QueryNode::Exact(value) => Conditions::Field(FieldCondition::BodyContains {
            pattern: StringMatch::whole_word(&value),
        }),
        _ => anyhow::bail!("unknown query node is not supported in rules conditions yet"),
    })
}

fn render_rules(rules: &[serde_json::Value], format: OutputFormat) -> anyhow::Result<String> {
    Ok(match format {
        OutputFormat::Json => serde_json::to_string_pretty(rules)?,
        OutputFormat::Jsonl => jsonl(rules)?,
        _ => {
            if rules.is_empty() {
                "No rules".to_string()
            } else {
                let mut out = format!(
                    "{:<36} {:<8} {:<8} {}\n",
                    "ID", "ENABLED", "PRIORITY", "NAME"
                );
                out.push_str(&format!("{}\n", "-".repeat(80)));
                for rule in rules {
                    out.push_str(&format!(
                        "{:<36} {:<8} {:<8} {}\n",
                        rule["id"].as_str().unwrap_or(""),
                        rule["enabled"].as_bool().unwrap_or(false),
                        rule["priority"].as_i64().unwrap_or_default(),
                        rule["name"].as_str().unwrap_or(""),
                    ));
                }
                out.trim_end().to_string()
            }
        }
    })
}

async fn get_rule(client: &mut IpcClient, key: String) -> anyhow::Result<serde_json::Value> {
    match client.request(Request::GetRule { rule: key }).await? {
        Response::Ok {
            data: ResponseData::RuleData { rule },
        } => Ok(rule),
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response"),
    }
}

pub async fn run(action: Option<RulesAction>, format: Option<OutputFormat>) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;

    match action.unwrap_or(RulesAction::List) {
        RulesAction::Form { rule } => match client.request(Request::GetRuleForm { rule }).await? {
            Response::Ok {
                data: ResponseData::RuleFormData { form },
            } => println!(
                "{}",
                if resolve_format(format) == OutputFormat::Jsonl {
                    jsonl(std::slice::from_ref(&form))?
                } else {
                    serde_json::to_string_pretty(&form)?
                }
            ),
            Response::Error { message, kind, .. } => {
                return Err(daemon_response_error(message, kind))
            }
            _ => anyhow::bail!("Unexpected rule form response"),
        },
        RulesAction::CategoryPreview { rule, form, delete } => {
            run_categories(&mut client, rule, form, None, delete, format).await?;
        }
        RulesAction::CategoryApply {
            rule,
            form,
            preview_token,
            delete,
        } => run_categories(&mut client, rule, form, Some(preview_token), delete, format).await?,
        RulesAction::TreatmentPreview { rule, form } => {
            run_treatment(&mut client, rule, form, None, format).await?;
        }
        RulesAction::TreatmentApply {
            rule,
            token,
            form,
            preview_token,
        } => {
            let token = token.or(preview_token).ok_or_else(|| {
                anyhow::anyhow!("Pass the preview token positionally or with --preview-token")
            })?;
            run_treatment(&mut client, rule, form, Some(token), format).await?;
        }
        RulesAction::List => match client.request(Request::ListRules).await? {
            Response::Ok {
                data: ResponseData::Rules { rules },
            } => println!("{}", render_rules(&rules, resolve_format(format))?),
            Response::Error { message, kind, .. } => {
                return Err(daemon_response_error(message, kind))
            }
            _ => anyhow::bail!("Unexpected response"),
        },
        RulesAction::Show { rule } => {
            let rule = get_rule(&mut client, rule).await?;
            println!("{}", serde_json::to_string_pretty(&rule)?);
        }
        RulesAction::Add {
            account,
            name,
            condition,
            action,
            priority,
        } => {
            let ast = parse_query(&condition).map_err(|e| anyhow::anyhow!(e.to_string()))?;
            let rule = Rule {
                account_id: account
                    .map(|value| value.parse::<mxr_core::AccountId>())
                    .transpose()?,
                id: RuleId::new(),
                name,
                enabled: true,
                priority,
                conditions: query_to_conditions(ast)?,
                actions: parse_actions(&resolve_category_names(&mut client, &action).await?)?,
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            };
            let value = serde_json::to_value(rule)?;
            match client.request(Request::UpsertRule { rule: value }).await? {
                Response::Ok {
                    data: ResponseData::RuleData { rule },
                } => println!("{}", rule["id"].as_str().unwrap_or("")),
                Response::Error { message, kind, .. } => {
                    return Err(daemon_response_error(message, kind))
                }
                _ => anyhow::bail!("Unexpected response"),
            }
        }
        RulesAction::Edit {
            rule,
            name,
            condition,
            action,
            priority,
            enable,
            disable,
        } => {
            let mut current: Rule = serde_json::from_value(get_rule(&mut client, rule).await?)?;
            if let Some(name) = name {
                current.name = name;
            }
            if let Some(condition) = condition {
                let ast = parse_query(&condition).map_err(|e| anyhow::anyhow!(e.to_string()))?;
                current.conditions = query_to_conditions(ast)?;
            }
            if let Some(action) = action {
                current.actions =
                    parse_actions(&resolve_category_names(&mut client, &action).await?)?;
            }
            if let Some(priority) = priority {
                current.priority = priority;
            }
            if enable {
                current.enabled = true;
            }
            if disable {
                current.enabled = false;
            }
            current.updated_at = chrono::Utc::now();
            let value = serde_json::to_value(current)?;
            match client.request(Request::UpsertRule { rule: value }).await? {
                Response::Ok {
                    data: ResponseData::RuleData { rule },
                } => println!("{}", serde_json::to_string_pretty(&rule)?),
                Response::Error { message, kind, .. } => {
                    return Err(daemon_response_error(message, kind))
                }
                _ => anyhow::bail!("Unexpected response"),
            }
        }
        RulesAction::Validate { condition, action } => {
            let ast = parse_query(&condition).map_err(|e| anyhow::anyhow!(e.to_string()))?;
            let conditions = query_to_conditions(ast)?;
            let actions = parse_actions(&resolve_category_names(&mut client, &action).await?)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "valid": true,
                    "conditions": conditions,
                    "actions": actions,
                }))?
            );
        }
        RulesAction::Enable { rule } => {
            let mut current: Rule = serde_json::from_value(get_rule(&mut client, rule).await?)?;
            current.enabled = true;
            current.updated_at = chrono::Utc::now();
            let value = serde_json::to_value(current)?;
            match client.request(Request::UpsertRule { rule: value }).await? {
                Response::Ok {
                    data: ResponseData::RuleData { rule },
                } => println!("{}", rule["enabled"].as_bool().unwrap_or(false)),
                Response::Error { message, kind, .. } => {
                    return Err(daemon_response_error(message, kind))
                }
                _ => anyhow::bail!("Unexpected response"),
            }
        }
        RulesAction::Disable { rule } => {
            let mut current: Rule = serde_json::from_value(get_rule(&mut client, rule).await?)?;
            current.enabled = false;
            current.updated_at = chrono::Utc::now();
            let value = serde_json::to_value(current)?;
            match client.request(Request::UpsertRule { rule: value }).await? {
                Response::Ok {
                    data: ResponseData::RuleData { rule },
                } => println!("{}", rule["enabled"].as_bool().unwrap_or(false)),
                Response::Error { message, kind, .. } => {
                    return Err(daemon_response_error(message, kind))
                }
                _ => anyhow::bail!("Unexpected response"),
            }
        }
        RulesAction::Delete { rule } => match client.request(Request::DeleteRule { rule }).await? {
            Response::Ok {
                data: ResponseData::Ack,
            } => println!("Deleted"),
            Response::Error { message, kind, .. } => {
                return Err(daemon_response_error(message, kind))
            }
            _ => anyhow::bail!("Unexpected response"),
        },
        RulesAction::DryRun { rule, all, after } => match client
            .request(Request::DryRunRules { rule, all, after })
            .await?
        {
            Response::Ok {
                data: ResponseData::RuleDryRun { results },
            } => println!("{}", serde_json::to_string_pretty(&results)?),
            Response::Error { message, kind, .. } => {
                return Err(daemon_response_error(message, kind))
            }
            _ => anyhow::bail!("Unexpected response"),
        },
        RulesAction::History { rule, limit } => match client
            .request(Request::ListRuleHistory { rule, limit })
            .await?
        {
            Response::Ok {
                data: ResponseData::RuleHistory { entries },
            } => println!("{}", serde_json::to_string_pretty(&entries)?),
            Response::Error { message, kind, .. } => {
                return Err(daemon_response_error(message, kind))
            }
            _ => anyhow::bail!("Unexpected response"),
        },
    }

    Ok(())
}

async fn resolve_category_names(client: &mut IpcClient, action: &str) -> anyhow::Result<String> {
    if !action.contains("-category:") {
        return Ok(action.to_string());
    }
    let categories = match client
        .request(Request::ListCategories { account_id: None })
        .await?
    {
        Response::Ok {
            data: ResponseData::Categories { categories },
        } => categories,
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected category catalog response"),
    };
    let parts = mxr_rules::action::parse_action_list(action)?
        .iter()
        .map(|part| {
            for prefix in ["add-category:", "remove-category:"] {
                if let Some(value) = part.trim().strip_prefix(prefix) {
                    if value.trim().parse::<mxr_core::CategoryId>().is_ok() {
                        return Ok(part.trim().to_string());
                    }
                    let category = categories
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case(value.trim()))
                        .ok_or_else(|| anyhow::anyhow!("Category not found: {value}"))?;
                    return Ok(format!("{prefix}{}", category.id));
                }
            }
            Ok(part.trim().to_string())
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    Ok(mxr_rules::action::format_action_list(&parts)?)
}

async fn run_categories(
    client: &mut IpcClient,
    rule: Option<String>,
    form_path: Option<std::path::PathBuf>,
    preview_token: Option<String>,
    delete: bool,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let form = if let Some(path) = form_path {
        let input = if path.as_os_str() == "-" {
            use std::io::Read;
            let mut input = String::new();
            std::io::stdin().read_to_string(&mut input)?;
            input
        } else {
            std::fs::read_to_string(path)?
        };
        serde_json::from_str::<RuleFormData>(&input)?
    } else {
        let rule = rule
            .ok_or_else(|| anyhow::anyhow!("Pass a saved rule or --form FILE (- reads stdin)"))?;
        match client.request(Request::GetRuleForm { rule }).await? {
            Response::Ok {
                data: ResponseData::RuleFormData { form },
            } => form,
            Response::Error { message, kind, .. } => {
                return Err(daemon_response_error(message, kind))
            }
            _ => anyhow::bail!("Unexpected response"),
        }
    };
    match client
        .request(Request::RuleCategories {
            delete,
            form,
            preview_token,
        })
        .await?
    {
        Response::Ok {
            data: ResponseData::RuleCategoriesResult { preview },
        } => println!(
            "{}",
            if resolve_format(format) == OutputFormat::Jsonl {
                jsonl(std::slice::from_ref(&preview))?
            } else {
                serde_json::to_string_pretty(&preview)?
            }
        ),
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response"),
    }
    Ok(())
}

async fn run_treatment(
    client: &mut IpcClient,
    rule: Option<String>,
    form_path: Option<std::path::PathBuf>,
    preview_token: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let form = if let Some(path) = form_path {
        let input = if path.as_os_str() == "-" {
            use std::io::Read;
            let mut input = String::new();
            std::io::stdin().read_to_string(&mut input)?;
            input
        } else {
            std::fs::read_to_string(path)?
        };
        serde_json::from_str::<RuleFormData>(&input)?
    } else {
        let rule = rule
            .ok_or_else(|| anyhow::anyhow!("Pass a saved rule or --form FILE (- reads stdin)"))?;
        match client.request(Request::GetRuleForm { rule }).await? {
            Response::Ok {
                data: ResponseData::RuleFormData { form },
            } => form,
            Response::Error { message, kind, .. } => {
                return Err(daemon_response_error(message, kind))
            }
            _ => anyhow::bail!("Unexpected response"),
        }
    };
    match client
        .request(Request::RuleTreatment {
            form,
            preview_token,
        })
        .await?
    {
        Response::Ok {
            data: ResponseData::RuleTreatmentResult { preview },
        } => println!("{}", render_treatment(&preview, resolve_format(format))?),
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response"),
    }
    Ok(())
}

fn render_treatment(
    preview: &RuleTreatmentPreviewData,
    format: OutputFormat,
) -> anyhow::Result<String> {
    match format {
        OutputFormat::Jsonl => jsonl(std::slice::from_ref(preview)),
        _ => Ok(serde_json::to_string_pretty(preview)?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorting_jsonl_is_one_compact_response() {
        let preview = RuleTreatmentPreviewData {
            token: Some("token".into()),
            applied: false,
            rule_id: None,
            result: RuleTreatmentSelectionData {
                matches: vec![],
                complete: true,
                scan_limit: 200,
                unavailable: 0,
                notice: "Synthetic preview".into(),
            },
        };
        let output = render_treatment(&preview, OutputFormat::Jsonl).unwrap();
        assert_eq!(output.lines().count(), 1);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&output).unwrap()["token"],
            "token"
        );
    }

    #[test]
    fn parse_actions_preserves_user_order() {
        let actions = parse_actions("mark-read,archive,label:Follow Up").unwrap();
        assert!(matches!(actions[0], RuleAction::MarkRead));
        assert!(matches!(actions[1], RuleAction::Archive));
        assert!(matches!(
            actions[2],
            RuleAction::AddLabel { ref label } if label == "Follow Up"
        ));
    }

    #[test]
    fn parse_actions_accepts_spam_and_move() {
        let actions = parse_actions("spam;Move: Archive").unwrap();
        assert!(matches!(actions[0], RuleAction::Spam));
        assert!(matches!(
            actions[1],
            RuleAction::Move { ref label } if label == "Archive"
        ));
        assert!(parse_actions("move:").is_err());
    }

    #[test]
    fn a_sorting_action_takes_the_old_and_new_mode_names() {
        for (spelling, treatment) in [
            ("messages", mxr_rules::Treatment::Messages),
            ("updates", mxr_rules::Treatment::Updates),
            ("Notices", mxr_rules::Treatment::Updates),
            ("reading", mxr_rules::Treatment::Reading),
            ("newsletters", mxr_rules::Treatment::Reading),
        ] {
            let actions = parse_actions(&format!("treatment:{spelling}")).unwrap();
            assert!(
                matches!(actions.as_slice(), [RuleAction::SetTreatment { treatment: set }] if *set == treatment),
                "{spelling}"
            );
        }
        assert!(parse_actions("treatment:records").is_err());
    }

    #[test]
    fn action_arrays_preserve_command_separators() {
        let actions = parse_actions(r#"["shell:echo a,b; echo done","archive"]"#).unwrap();
        assert!(matches!(
            actions.as_slice(),
            [RuleAction::ShellHook { command }, RuleAction::Archive] if command == "echo a,b; echo done"
        ));
        assert!(parse_actions(r#"["mark-read",false]"#).is_err());
        assert!(parse_actions("[]").is_err());
    }

    #[test]
    fn query_to_conditions_supports_cc_and_boolean_combinations() {
        let single_ast = parse_query("cc:mention@noreply.github.com").unwrap();
        let single = query_to_conditions(single_ast).unwrap();
        assert_eq!(
            serde_json::to_value(&single).unwrap(),
            serde_json::json!({
                "type": "field",
                "field": "cc",
                "pattern": {
                    "type": "contains",
                    "value": "mention@noreply.github.com"
                }
            })
        );
        if let Conditions::Field(FieldCondition::Cc { pattern }) = single {
            assert!(pattern.matches("mention@noreply.github.com"));
            assert!(!pattern.matches("subscribed@noreply.github.com"));
        }

        let compound_ast = parse_query(
            "from:notifications@github.com NOT (cc:mention@noreply.github.com OR cc:assign@noreply.github.com)",
        )
        .unwrap();
        let compound = query_to_conditions(compound_ast).unwrap();
        let json = serde_json::to_value(&compound).unwrap();
        assert_eq!(json["type"], "and");
        assert_eq!(json["conditions"][0]["field"], "from");
        assert_eq!(json["conditions"][1]["type"], "not");
        assert_eq!(json["conditions"][1]["condition"]["type"], "or");
        assert_eq!(
            json["conditions"][1]["condition"]["conditions"][0]["field"],
            "cc"
        );
        assert_eq!(
            json["conditions"][1]["condition"]["conditions"][1]["field"],
            "cc"
        );

        let rejected_ast = parse_query("bcc:hidden@example.com").unwrap();
        assert!(query_to_conditions(rejected_ast).is_err());
    }
}
