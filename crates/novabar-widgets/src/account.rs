//! Shared pieces for widgets backed by an OAuth account (Gmail, Google
//! Calendar, Spotify): the "connect" card and the account/client fields.

use novabar_core::{
    AccountAction, ActionOutcome, ConfigField, ConfigFieldKind, ControlButton, ControlsView, DataError, Health,
    WidgetAction, WidgetBody, WidgetView,
};

const LINK: &str = "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1 M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1";

/// Whether the error means the user has to (re)connect the account.
pub(crate) fn needs_connect(error: Option<&DataError>) -> bool {
    matches!(error, Some(DataError::MissingSecret(_) | DataError::Unauthorized))
}

/// Card shown while the account is not connected (or was revoked).
pub(crate) fn connect_view(title: &str, service: &str, error: Option<&DataError>) -> WidgetView {
    let revoked = matches!(error, Some(DataError::Unauthorized));
    WidgetView {
        compact: "Connect".into(),
        title: title.into(),
        health: if revoked { Health::Warning } else { Health::Unsupported },
        body: WidgetBody::Controls(ControlsView {
            headline: if revoked { "Sign-in expired".into() } else { "Not connected".into() },
            subline: novabar_core::t!("Sign in with {} in your browser", service),
            caption: if revoked {
                "Reconnect to continue".into()
            } else {
                "Add your OAuth client in Customize first".into()
            },
            buttons: vec![ControlButton {
                id: "connect".into(),
                icon: LINK.into(),
                label: novabar_core::t!("Connect {}", service),
                enabled: true,
                primary: true,
            }],
            level: None,
        }),
        ..Default::default()
    }
}

/// Route the card's Connect button.
pub(crate) fn on_connect(action: &WidgetAction, account: &'static str) -> Option<ActionOutcome> {
    matches!(action, WidgetAction::Named(id) if id == "connect").then(|| ActionOutcome::account(AccountAction::Connect(account)))
}

pub(crate) fn google_fields(account: &'static str) -> Vec<ConfigField> {
    vec![
        ConfigField {
            key: "google_client_id",
            label: "Google OAuth client ID",
            kind: ConfigFieldKind::Secret { hint: "Google Cloud Console → Credentials → Desktop app" },
        },
        ConfigField {
            key: "google_client_secret",
            label: "Google OAuth client secret",
            kind: ConfigFieldKind::Secret { hint: "Shown next to the client ID" },
        },
        ConfigField { key: account, label: "Google account", kind: ConfigFieldKind::Account { hint: "Not connected" } },
    ]
}

/// Shorten to `max` characters with an ellipsis.
pub(crate) fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
