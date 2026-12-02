//! Connecting and disconnecting OAuth accounts (Gmail, Google Calendar,
//! Spotify). Runs on the runtime's async executor; reports through tray
//! notifications because the browser, not NovaBar, has focus meanwhile.

use std::sync::atomic::{AtomicBool, Ordering};

use novabar_core::AccountAction;
use novabar_integrations::oauth::{self, AccountSpec, StoredGrant};
use novabar_integrations::{Http, Secret};
use tokio::sync::mpsc::UnboundedSender;

use crate::{controller, platform};
use novabar_core::i18n::tr_str;
use novabar_core::t;

/// The sign-in error in the interface language.
fn describe(e: &oauth::ConnectError) -> String {
    use oauth::ConnectError::*;
    match e {
        MissingClient(what) => t!("add your {} in Customize first", tr_str(what)),
        PortInUse(port) => t!("port {} is in use — close the other sign-in or app using it", port),
        Browser(why) => t!("could not open the browser: {}", why),
        Denied => t!("sign-in was cancelled").into(),
        TimedOut => t!("sign-in timed out").into(),
        Token(why) => tr_str(why).to_owned(),
    }
}

/// One sign-in at a time (they share the loopback port).
static SIGNING_IN: AtomicBool = AtomicBool::new(false);

struct SignInGuard;

impl Drop for SignInGuard {
    fn drop(&mut self) {
        SIGNING_IN.store(false, Ordering::SeqCst);
    }
}

fn notify(title: String, body: String) {
    tracing::info!(%title, %body, "account");
    let _ = novabar_ui::slint::invoke_from_event_loop(move || {
        controller::with_controller(move |c| c.notify(&title, &body));
    });
}

async fn secret(name: &'static str) -> Option<String> {
    tokio::task::spawn_blocking(move || platform::secret_get(name)).await.ok().flatten()
}

pub async fn run(action: AccountAction, done: UnboundedSender<String>) {
    let (AccountAction::Connect(name) | AccountAction::Disconnect(name)) = action;
    let Some(spec) = oauth::spec(name) else {
        tracing::warn!(account = name, "unknown account");
        return;
    };
    let http = match Http::new() {
        Ok(h) => h,
        Err(e) => return notify(t!("{} sign-in failed", tr_str(spec.label)), e),
    };
    match action {
        AccountAction::Connect(_) => connect(&http, spec, &done).await,
        AccountAction::Disconnect(_) => disconnect(&http, spec, &done).await,
    }
}

async fn connect(http: &Http, spec: &'static AccountSpec, done: &UnboundedSender<String>) {
    if SIGNING_IN.swap(true, Ordering::SeqCst) {
        return notify(t!("Sign-in already in progress").into(), t!("Finish or close the other sign-in in your browser.").into());
    }
    let _guard = SignInGuard;
    let fail = |e: String| notify(t!("{} sign-in failed", tr_str(spec.label)), e);
    let Some(client_id) = secret(spec.client_id_secret).await else {
        return fail(describe(&oauth::ConnectError::MissingClient("OAuth client ID")));
    };
    let client_secret = match spec.client_secret_secret {
        Some(n) => match secret(n).await {
            Some(s) => Some(s),
            None => return fail(describe(&oauth::ConnectError::MissingClient("OAuth client secret"))),
        },
        None => None,
    };
    tracing::info!(account = spec.account, "starting browser sign-in");
    let result = oauth::connect(
        http,
        spec,
        spec.authorize_url,
        spec.token_url,
        &client_id,
        client_secret.as_deref(),
        oauth::REDIRECT_PORT,
        oauth::SIGN_IN_TIMEOUT,
        |url| platform::open_url(url.as_str()).map_err(|e| e.to_string()),
    )
    .await;
    match result {
        Ok(grant) => {
            let value = grant.to_secret();
            let name = spec.account;
            let saved = tokio::task::spawn_blocking(move || platform::secret_set(name, value.expose())).await;
            match saved {
                Ok(Ok(())) => {
                    let _ = done.send(spec.account.to_owned());
                    notify(t!("{} connected", tr_str(spec.label)), t!("Saved in {}.", platform::SECRET_STORE_NAME));
                }
                Ok(Err(e)) => fail(t!("could not save the sign-in: {}", e)),
                Err(e) => fail(e.to_string()),
            }
        }
        Err(e) => fail(describe(&e)),
    }
}

async fn disconnect(http: &Http, spec: &'static AccountSpec, done: &UnboundedSender<String>) {
    if let (Some(url), Some(stored)) = (spec.revoke_url, secret(spec.account).await) {
        if let Ok(grant) = StoredGrant::parse(&Secret::new(stored)) {
            if let Err(e) = oauth::revoke(http, url, &grant).await {
                tracing::warn!(account = spec.account, error = ?e, "token revocation failed; removing locally anyway");
            }
        }
    }
    let name = spec.account;
    let _ = tokio::task::spawn_blocking(move || platform::secret_delete(name)).await;
    oauth::forget(spec.account);
    let _ = done.send(spec.account.to_owned());
    notify(t!("{} disconnected", tr_str(spec.label)), t!("NovaBar no longer has access to this account.").into());
}
