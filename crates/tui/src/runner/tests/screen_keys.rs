use super::*;
use crate::action::{action_allowed_in_context, UiContext};
use crate::app::{AccountFormMode, AnalyticsView, AssistantFocus, RulesPanel, StorageMode};
use mxr_client::{ops, Command};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
enum Unlisted {
    Shared,
    Nothing,
}

type ScreenProbe = (&'static str, fn(&mut App), &'static str, Unlisted);

const SCREENS: &[ScreenProbe] = &[
    ("rules", rules, "rules", Unlisted::Shared),
    ("rules-form", rules_form, "rules", Unlisted::Nothing),
    ("accounts", accounts, "accounts", Unlisted::Shared),
    (
        "accounts-form",
        accounts_form,
        "accounts",
        Unlisted::Nothing,
    ),
    ("diagnostics", diagnostics, "diagnostics", Unlisted::Shared),
    (
        "analytics",
        |app| analytics(app, AnalyticsView::CadenceDrift),
        "analytics",
        Unlisted::Shared,
    ),
    (
        "analytics-storage",
        |app| analytics(app, AnalyticsView::Storage),
        "analytics",
        Unlisted::Shared,
    ),
    (
        "analytics-stale",
        |app| analytics(app, AnalyticsView::StaleThreads),
        "analytics",
        Unlisted::Shared,
    ),
    (
        "analytics-contacts",
        |app| analytics(app, AnalyticsView::Contacts),
        "analytics",
        Unlisted::Shared,
    ),
    (
        "analytics-response-time",
        |app| analytics(app, AnalyticsView::ResponseTime),
        "analytics",
        Unlisted::Shared,
    ),
    (
        "analytics-subscriptions",
        |app| analytics(app, AnalyticsView::Subscriptions),
        "analytics",
        Unlisted::Shared,
    ),
    (
        "analytics-wrapped",
        |app| analytics(app, AnalyticsView::Wrapped),
        "analytics",
        Unlisted::Shared,
    ),
    ("deliveries", deliveries, "deliveries", Unlisted::Shared),
    (
        "search",
        |app| search(app, SearchPane::Results),
        "search",
        Unlisted::Shared,
    ),
    (
        "search-preview",
        |app| search(app, SearchPane::Preview),
        "reader",
        Unlisted::Shared,
    ),
    ("search-editor", search_editor, "search", Unlisted::Nothing),
    ("invites", invites, "invites", Unlisted::Shared),
    (
        "assistant",
        |app| assistant(app, AssistantFocus::Pane),
        "assistant",
        Unlisted::Nothing,
    ),
    (
        "assistant-input",
        |app| assistant(app, AssistantFocus::Input),
        "assistant",
        Unlisted::Nothing,
    ),
];

fn rules(app: &mut App) {
    app.screen = Screen::Rules;
    app.rules.page.panel = RulesPanel::DryRun;
}

fn rules_form(app: &mut App) {
    app.screen = Screen::Rules;
    app.rules.page.form.visible = true;
}

fn accounts(app: &mut App) {
    app.screen = Screen::Accounts;
    app.accounts.page.onboarding_required = false;
}

fn accounts_form(app: &mut App) {
    accounts(app);
    app.accounts.page.form.visible = true;
    app.accounts.page.form.mode = AccountFormMode::Gmail;
}

fn diagnostics(app: &mut App) {
    app.screen = Screen::Diagnostics;
}

fn analytics(app: &mut App, view: AnalyticsView) {
    app.screen = Screen::Analytics;
    app.analytics.view = view;
    app.analytics.storage_mode = StorageMode::Breakdown;
}

fn deliveries(app: &mut App) {
    app.screen = Screen::Deliveries;
    app.deliveries.preview_active = true;
}

fn search(app: &mut App, pane: SearchPane) {
    app.screen = Screen::Search;
    app.search.page.editing = false;
    app.search.page.active_pane = pane;
}

fn search_editor(app: &mut App) {
    app.screen = Screen::Search;
    app.search.page.editing = true;
}

fn invites(app: &mut App) {
    app.screen = Screen::Mailbox;
    app.mailbox.mailbox_view = MailboxView::CalendarInvites;
    app.mailbox.active_pane = ActivePane::MailList;
}

fn assistant(app: &mut App, focus: AssistantFocus) {
    app.screen = Screen::Mailbox;
    app.assistant.open = true;
    app.assistant.focus = focus;
}

fn places(screen: &str) -> Vec<&str> {
    match screen {
        "analytics-wrapped" => vec![screen],
        view if view.starts_with("analytics-") => vec!["analytics", view],
        _ => vec![screen],
    }
}

fn defined(screen: &str) -> BTreeMap<String, String> {
    let mut keys = BTreeMap::new();
    for place in places(screen) {
        for binding in mxr_keymap::defaults().actions.iter().flat_map(|a| &a.tui) {
            if binding.contexts.includes(place) {
                for key in &binding.keys {
                    keys.insert(key.clone(), binding.name.clone());
                }
            }
        }
    }
    keys
}

pub(super) fn screen_probe_keys() -> Vec<(KeyEvent, String)> {
    let mut keys = super::keymap::probe_keys();
    keys.push((
        KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT),
        "Shift+Tab".into(),
    ));
    keys.push((
        KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT),
        "Alt+Enter".into(),
    ));
    keys
}

#[test]
fn screen_keys_are_what_the_definition_says() {
    let keymap = mxr_keymap::defaults();
    let keys = screen_probe_keys();
    let mut wrong = Vec::new();
    for (screen, setup, moved_place, unlisted) in SCREENS {
        let defined = defined(screen);
        for key in defined.keys() {
            if !keys.iter().any(|(_, name)| name == key) {
                wrong.push(format!("{screen} `{key}`: not a key the probe presses"));
            }
        }
        let press = |event: KeyEvent| {
            let mut app = App::new();
            setup(&mut app);
            app.handle_key(event)
        };
        let context: UiContext = {
            let mut app = App::new();
            setup(&mut app);
            app.current_ui_context()
        };
        for (event, name) in &keys {
            let got = press(*event);
            let unlisted_does = match unlisted {
                Unlisted::Shared => InputHandler::new().handle_key(*event),
                Unlisted::Nothing => None,
            }
            .filter(|action| action_allowed_in_context(action, context))
            .filter(|action| {
                *screen != "invites"
                    || !matches!(action, Action::NextSearchResult | Action::PrevSearchResult)
            });
            let echo = (event
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                && got == press(KeyEvent::new(event.code, KeyModifiers::NONE)))
                || (name == "q" && got == press(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
            match defined.get(name) {
                Some(inline) if inline.starts_with("inline:") => {
                    if let Some(action) = got {
                        wrong.push(format!(
                            "{screen} `{name}`: listed as {inline} but runs {action:?}"
                        ));
                    }
                }
                Some(listed) => {
                    let got = got.map(|action| format!("{action:?}"));
                    if got.as_deref() != Some(listed.as_str()) {
                        wrong.push(format!(
                            "{screen} `{name}`: listed as {listed} but runs {got:?}"
                        ));
                    }
                }
                None if echo || keymap.moved_from(moved_place, name).is_some() => {}
                None if matches!(unlisted, Unlisted::Nothing) && got.is_none() => {}
                None if got != unlisted_does => {
                    wrong.push(format!(
                        "{screen} `{name}`: runs {got:?} (unlisted: {unlisted_does:?}) but the definition doesn't list it"
                    ));
                }
                None => {}
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const NOT_PROBED: &[&str] = &[
    // Dispatched from the definition itself (`compose_assist.rs`).
    "compose-assist-proof",
];

#[test]
fn every_screen_with_keys_is_probed() {
    let keymap = mxr_keymap::defaults();
    let unprobed: Vec<&str> = mxr_keymap::SCREEN_CONTEXTS
        .into_iter()
        .filter(|place| {
            keymap
                .actions
                .iter()
                .flat_map(|a| &a.tui)
                .any(|b| !b.keys.is_empty() && b.contexts.includes(place))
        })
        .filter(|place| {
            !SCREENS.iter().any(|(screen, ..)| screen == place) && !NOT_PROBED.contains(place)
        })
        .collect();
    assert!(unprobed.is_empty(), "add {unprobed:?} to SCREENS");
}

#[test]
fn u_on_deliveries_puts_back_the_parcel_just_closed_and_a_failure_is_said() {
    use mxr_client::types::DeliveryData;
    let mut app = App::new();
    let parcel = |name: &str| DeliveryData {
        id: mxr_core::DeliveryId::new(),
        account_id: mxr_core::AccountId::new(),
        merchant: Some(name.into()),
        carrier: None,
        tracking_number: None,
        tracking_url: None,
        order_number: None,
        status: "in_transit".into(),
        eta_from: None,
        eta_until: None,
        delivered_at: None,
        items: Vec::new(),
        confidence: 1.0,
        source: "schema".into(),
        thread_id: None,
        last_event_at: chrono::Utc::now(),
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
        resolved_at: None,
        dismissed_at: None,
        message_ids: Vec::new(),
    };
    let rows = vec![parcel("First"), parcel("Second")];
    app.screen = Screen::Deliveries;
    app.deliveries.set_rows(rows.clone());
    let key = |code| crossterm::event::KeyEvent::new(code, crossterm::event::KeyModifiers::NONE);

    app.handle_key(key(crossterm::event::KeyCode::Char('j')));
    app.handle_key(key(crossterm::event::KeyCode::Char('d')));
    let dismiss = app.pending_delivery_change.take().expect("a dismiss");
    assert!(matches!(
        &dismiss.request,
        Command::DismissDelivery(ops::DismissDelivery { delivery_id }) if *delivery_id == rows[1].id
    ));
    app.delivery_changed(dismiss, Ok(()), Ok(rows[..1].to_vec()));

    app.handle_key(key(crossterm::event::KeyCode::Char('u')));
    let reopen = app.pending_delivery_change.take().expect("a reopen");
    assert!(matches!(
        &reopen.request,
        Command::ReopenDelivery(ops::ReopenDelivery { delivery_id }) if *delivery_id == rows[1].id
    ));
    app.delivery_changed(
        reopen,
        Err(mxr_core::MxrError::Ipc("no daemon".into())),
        Ok(rows[..1].to_vec()),
    );
    app.handle_key(key(crossterm::event::KeyCode::Char('u')));
    let reopen = app
        .pending_delivery_change
        .take()
        .expect("a failed reopen can be tried again");
    app.delivery_changed(reopen, Ok(()), Ok(rows.clone()));
    assert_eq!(app.deliveries.selected, 1, "the cursor returns to it");

    app.handle_key(key(crossterm::event::KeyCode::Char('r')));
    let resolve = app.pending_delivery_change.take().expect("a resolve");
    app.delivery_changed(
        resolve,
        Err(mxr_core::MxrError::Ipc("no daemon".into())),
        Ok(rows.clone()),
    );
    assert!(app
        .status_message
        .as_deref()
        .is_some_and(|status| status.contains("Could not change the delivery")));
    assert!(app.deliveries.closed.is_none(), "nothing to undo");

    app.handle_key(key(crossterm::event::KeyCode::Char('d')));
    let earlier = app.pending_delivery_change.take().expect("a dismiss");
    app.handle_key(key(crossterm::event::KeyCode::Char('u')));
    let later = app.pending_delivery_change.take().expect("a reopen");
    app.delivery_changed(later, Ok(()), Ok(rows.clone()));
    app.delivery_changed(earlier, Ok(()), Ok(rows[..1].to_vec()));
    assert_eq!(app.deliveries.rows.len(), 2, "a late answer is not shown");

    app.deliveries.rows[1].delivered_at = Some(chrono::Utc::now());
    app.handle_key(key(crossterm::event::KeyCode::Char('r')));
    assert!(
        app.pending_delivery_change.is_none() && app.deliveries.closed.is_none(),
        "a delivered parcel has nothing to resolve or undo"
    );
}
