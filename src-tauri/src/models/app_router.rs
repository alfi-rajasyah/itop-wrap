//! The app's model registry: the session model (always) and the workspace (while signed in),
//! behind [`crate::router::Router`]. Port of `SessionModel`'s workspace handling, `RootView` and
//! the App scene's commands (W/App.swift).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::task::AbortHandle;

use itop_kit::{ITopError, Session, SessionError, SessionService, SettingsStore, TransportError};
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::format::Fmt;
use super::new_ticket::NewTicketStart;
use super::prefs::Prefs;
use super::records::{ListScope, SidebarItem};
use super::seams::{Model, ModelContext};
use super::session::{FocusField, SessionIntent, SessionModelState, SessionState, SignInResult};
use super::settings::Settings;
use super::workspace::{WORKSPACE_MODEL_IDS, Workspace};
use crate::error::AppError;
use crate::hub::Hub;
use crate::native::Native;
use crate::router::{NativeEvent, Router};

/// What the app is built from. `run()` fills it with the in-memory password store, defaults store, Tauri
/// hub sink and native layer; tests with in-memory ones.
pub struct AppConfig {
    /// Sign-in, restore and sign-out (see [`session_service`]).
    pub service: SessionService,
    /// The settings store (UserDefaults): View options and the running timer.
    pub prefs: Arc<dyn Prefs>,
    pub hub: Hub,
    pub native: Arc<dyn Native>,
    /// Dates and sizes (en_US, the Mac's time zone in the app).
    pub fmt: Fmt,
    /// `ITOPWRAP_TRACE=1` in debug builds.
    pub trace: bool,
}

/// The real `SessionService`: the system's TLS through reqwest, the given password store and settings,
/// and the write access the build and its debug switches allow (checklist section 17).
pub fn session_service(
    secrets: Arc<dyn itop_kit::SecretStore>,
    settings: Arc<dyn SettingsStore>,
    env: &HashMap<String, String>,
) -> Result<SessionService, TransportError> {
    let switches = super::debug::switches(env, !cfg!(debug_assertions));
    Ok(
        SessionService::new(secrets, itop_kit::SessionSettings::new(settings))?
            .with_write_access(switches.write_access),
    )
}

/// Signed in, the app signs you out after this long without use (docs/memory-only-password.md).
pub const IDLE_LIMIT_HOURS: i64 = 12;
/// How often the idle check runs while you're signed in.
const IDLE_CHECK: Duration = Duration::from_secs(30);

struct RouterInner {
    service: SessionService,
    prefs: Arc<dyn Prefs>,
    hub: Hub,
    native: Arc<dyn Native>,
    fmt: Fmt,
    trace: bool,
    session: Mutex<SessionModelState>,
    /// Settings: there signed in and signed out.
    settings: Settings,
    workspace: Mutex<Option<Workspace>>,
    /// When you last used the app (wall clock, `Native::now()`), while signed in.
    last_use: Mutex<LastUse>,
    /// The idle check, while signed in.
    idle_check: Mutex<Option<AbortHandle>>,
}

/// The countdown to signing out after 12 hours without use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LastUse {
    /// Signed out: nothing to count.
    Off,
    Since(DateTime<Utc>),
    /// The limit passed and the idle sign-out has begun (claimed once, by the check or a use).
    SigningOut,
}

/// What a use found (see [`AppRouter::used`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    /// Counted (or signed out, where there's nothing to count).
    Counted,
    /// Too late: the limit had passed, so this use must run the idle sign-out.
    Expired,
    /// The idle sign-out is under way.
    SigningOut,
}

/// Routes intents to the models, serves the `itop://` assets and handles native events.
#[derive(Clone)]
pub struct AppRouter(Arc<RouterInner>);

fn decode<T: DeserializeOwned>(intent: Value) -> Result<T, AppError> {
    serde_json::from_value(intent).map_err(AppError::invalid_intent)
}

fn is_known(model: &str) -> bool {
    model == "session" || model == super::settings::MODEL_ID || WORKSPACE_MODEL_IDS.contains(&model)
}

impl AppRouter {
    /// Starts in `restoring`; send [`NativeEvent::Launched`] to run the restore (AUTH-1).
    pub fn new(config: AppConfig) -> AppRouter {
        let session =
            SessionModelState::new(config.service.saved_server(), config.service.saved_user());
        let settings = Settings::new(config.hub.clone(), config.native.clone());
        let router = AppRouter(Arc::new(RouterInner {
            service: config.service,
            prefs: config.prefs,
            hub: config.hub,
            native: config.native,
            fmt: config.fmt,
            trace: config.trace,
            settings,
            session: Mutex::new(session),
            workspace: Mutex::new(None),
            last_use: Mutex::new(LastUse::Off),
            idle_check: Mutex::new(None),
        }));
        router.publish_session();
        router
    }

    fn session(&self) -> MutexGuard<'_, SessionModelState> {
        self.0.session.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The signed-in workspace, if any.
    pub fn workspace(&self) -> Option<Workspace> {
        self.0
            .workspace
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn publish_session(&self) {
        let snapshot = self.session().snapshot();
        self.0.hub.publish("session", &snapshot);
    }

    /// The `state` setter with its `didSet { updateWorkspace() }`.
    fn set_state(&self, state: SessionState) {
        let (was_in, now_in, session) = {
            let mut s = self.session();
            let was_in = matches!(s.state, SessionState::SignedIn(_));
            s.set_state(state);
            let session = match &s.state {
                SessionState::SignedIn(session) => Some(session.clone()),
                _ => None,
            };
            (was_in, session.is_some(), session)
        };
        self.update_workspace(session);
        if now_in && !was_in {
            self.start_idle_check();
        } else if !now_in {
            self.stop_idle_check();
        }
        self.publish_session();
        if was_in != now_in {
            self.0.native.session_changed(now_in);
        }
    }

    // MARK: Sign out after 12 hours without use

    fn last_use(&self) -> MutexGuard<'_, LastUse> {
        self.0.last_use.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn idle_check(&self) -> MutexGuard<'_, Option<AbortHandle>> {
        self.0.idle_check.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// You did something: the countdown starts again. Signed out, there's nothing to count. If
    /// the limit has already passed (the Mac slept through the 30 s check), it doesn't count:
    /// the caller signs out instead.
    fn used(&self) -> Use {
        let now = self.0.native.now();
        let mut last = self.last_use();
        match *last {
            LastUse::Off => Use::Counted,
            LastUse::SigningOut => Use::SigningOut,
            LastUse::Since(at) if now - at >= chrono::Duration::hours(IDLE_LIMIT_HOURS) => {
                *last = LastUse::SigningOut;
                Use::Expired
            }
            LastUse::Since(_) => {
                *last = LastUse::Since(now);
                Use::Counted
            }
        }
    }

    /// Counts a use from a window or a native event. Returns false when you're past the limit:
    /// the idle sign-out has run (or is running), and what you did is answered as signed out.
    async fn admit(&self) -> bool {
        match self.used() {
            Use::Counted => true,
            Use::SigningOut => false,
            Use::Expired => {
                if let Some(check) = self.idle_check().take() {
                    check.abort();
                }
                self.sign_out_idle().await;
                false
            }
        }
    }

    fn start_idle_check(&self) {
        *self.last_use() = LastUse::Since(self.0.native.now());
        let router = self.clone();
        let handle = tokio::spawn(async move { router.idle_loop().await }).abort_handle();
        if let Some(old) = self.idle_check().replace(handle) {
            old.abort();
        }
    }

    fn stop_idle_check(&self) {
        *self.last_use() = LastUse::Off;
        if let Some(handle) = self.idle_check().take() {
            handle.abort();
        }
    }

    async fn idle_loop(&self) {
        loop {
            tokio::time::sleep(IDLE_CHECK).await;
            let expired = {
                let mut last = self.last_use();
                match *last {
                    LastUse::Off | LastUse::SigningOut => return,
                    LastUse::Since(at) => {
                        let expired =
                            self.0.native.now() - at >= chrono::Duration::hours(IDLE_LIMIT_HOURS);
                        if expired {
                            *last = LastUse::SigningOut;
                        }
                        expired
                    }
                }
            };
            if expired {
                // This task ends here; signing out mustn't abort it halfway.
                self.idle_check().take();
                self.sign_out_idle().await;
                return;
            }
        }
    }

    /// Saves a running timer while the password is still known, then signs out with a notice.
    async fn sign_out_idle(&self) {
        let mut notice = format!(
            "You were signed out after {IDLE_LIMIT_HOURS} hours without use. Sign in again."
        );
        if let Some(ws) = self.workspace()
            && let Some(timer) = ws.timer_stop_for_sign_out().await
        {
            notice = format!("{notice} {timer}");
        }
        self.sign_out_with(Some(notice));
    }

    /// `updateWorkspace()`: the same user on the same server keeps the workspace (AUTH-32); any
    /// other session builds a new one; signed out there is none.
    fn update_workspace(&self, session: Option<Arc<Session>>) {
        let mut slot = self.0.workspace.lock().unwrap_or_else(|e| e.into_inner());
        match session {
            Some(session) => {
                if let Some(ws) = slot.as_ref() {
                    let same = ws.session().user.user_id == session.user.user_id
                        && ws.session().client.server == session.client.server;
                    if same {
                        return;
                    }
                    ws.stop();
                    ws.clear_snapshots();
                }
                let ctx = ModelContext {
                    session,
                    hub: self.0.hub.gated(),
                    native: self.0.native.clone(),
                };
                let ws = Workspace::new(ctx, self.0.fmt, self.0.prefs.clone(), self.0.trace);
                ws.start();
                *slot = Some(ws);
            }
            None => {
                if let Some(ws) = slot.take() {
                    ws.stop();
                    ws.clear_snapshots();
                }
            }
        }
    }

    /// `restore()` (AUTH-1…5). It doesn't go back to `restoring` on "Try again".
    pub async fn restore(&self) {
        let result = self.0.service.restore().await;
        self.set_state(SessionModelState::restored(result));
    }

    /// `LoginView.submit` + `SessionModel.signIn(password:)` (AUTH-14…21).
    async fn sign_in(&self, password: &str) -> SignInResult {
        let (server, user) = {
            let mut s = self.session();
            if s.form.signing {
                return SignInResult {
                    ok: false,
                    focus: None,
                };
            }
            s.form.error = None;
            let user_empty = super::list::trim_spaces(&s.user).is_empty();
            s.form.missing_fields = user_empty || password.is_empty();
            if s.form.missing_fields {
                drop(s);
                self.publish_session();
                return SignInResult {
                    ok: false,
                    focus: Some(if user_empty {
                        FocusField::User
                    } else {
                        FocusField::Password
                    }),
                };
            }
            s.form.signing = true;
            (s.server.clone(), s.user.clone())
        };
        self.publish_session();
        match self.0.service.sign_in(&server, &user, password).await {
            Ok(session) => {
                {
                    let mut s = self.session();
                    s.server = session.client.server.base_url().to_owned();
                }
                // `selection = .myTickets`: a new workspace starts there; a kept one is switched.
                let kept = self.workspace();
                self.set_state(SessionState::SignedIn(Arc::new(session)));
                if let (Some(old), Some(now)) = (kept, self.workspace())
                    && Arc::ptr_eq(&old.0, &now.0)
                {
                    now.shell_select(SidebarItem::MyTickets).await;
                }
                self.session().form.signing = false;
                self.publish_session();
                SignInResult {
                    ok: true,
                    focus: None,
                }
            }
            Err(e) => {
                let error = match e {
                    SessionError::ITop(e) => e,
                    SessionError::Keychain(_) => ITopError::UnexpectedResponse,
                };
                let focus =
                    (error == ITopError::InvalidCredentials).then_some(FocusField::Password);
                {
                    let mut s = self.session();
                    s.form.error = Some(error);
                    s.form.signing = false;
                }
                self.publish_session();
                SignInResult { ok: false, focus }
            }
        }
    }

    /// `signOut()` (AUTH-30, AUTH-31): the password goes from memory; the timer stays saved.
    fn sign_out(&self) {
        self.sign_out_with(None);
    }

    fn sign_out_with(&self, notice: Option<String>) {
        let session = match &self.session().state {
            SessionState::SignedIn(s) => Some(s.clone()),
            _ => None,
        };
        if let Some(session) = session {
            let _ = self.0.service.sign_out(&session);
        }
        self.set_state(SessionState::SignedOut { notice });
    }

    async fn dispatch_session(&self, intent: SessionIntent) -> Result<Value, AppError> {
        match intent {
            SessionIntent::SetServer { server } => {
                self.session().server = server;
                self.publish_session();
            }
            SessionIntent::SetUser { user } => {
                self.session().user = user;
                self.publish_session();
            }
            SessionIntent::SignIn { password } => {
                let result = self.sign_in(&password).await;
                return serde_json::to_value(result).map_err(AppError::internal);
            }
            SessionIntent::RetryRestore => self.restore().await,
            SessionIntent::SignInWithAnotherAccount => {
                self.set_state(SessionState::SignedOut { notice: None })
            }
            SessionIntent::SignOut => self.sign_out(),
        }
        Ok(Value::Null)
    }
}

/// Routes an intent to a workspace model (every id but `session`).
pub(crate) async fn route_workspace(
    ws: &Workspace,
    model: &str,
    intent: Value,
) -> Result<Value, AppError> {
    {
        let scope_of = |id: &str| -> Result<ListScope, AppError> {
            ListScope::from_raw(id.split_once(':').map_or("", |(_, s)| s))
                .ok_or_else(|| AppError::unknown_model(model))
        };
        match model {
            "shell" => ws.dispatch_shell(decode(intent)?).await,
            "options" => ws.dispatch_options(decode(intent)?).await,
            "timer" => ws.dispatch_timer(decode(intent)?).await,
            "menubar" => ws.dispatch_menubar(decode(intent)?).await,
            "update" => ws.dispatch_update(decode(intent)?).await,
            m if m.starts_with("list:") => ws.dispatch_list(scope_of(m)?, decode(intent)?).await,
            m if m.starts_with("detail:") => {
                ws.dispatch_detail(scope_of(m)?, decode(intent)?).await
            }
            m if m.starts_with("assign:") => {
                ws.dispatch_assign(scope_of(m)?, decode(intent)?).await
            }
            m if m.starts_with("pending:") => {
                ws.dispatch_pending(scope_of(m)?, decode(intent)?).await
            }
            "resolve:window" => {
                ws.dispatch_resolve(super::sheets::ResolveAt::Window, decode(intent)?)
                    .await
            }
            m if m.starts_with("resolve:") => {
                ws.dispatch_resolve(
                    super::sheets::ResolveAt::Sheet(scope_of(m)?),
                    decode(intent)?,
                )
                .await
            }
            "newTicket:sheet" | "newTicket:window" | "editTicket" | "cmdb" | "orgs" | "people" => {
                let Some(s) = ws.standalone().cloned() else {
                    return Err(AppError::internal(format!("{model} doesn't exist.")));
                };
                match model {
                    "newTicket:sheet" | "newTicket:window" | "editTicket" => {
                        s.new_tickets.dispatch(model, intent).await
                    }
                    "cmdb" => s.cmdb.dispatch(model, intent).await,
                    "orgs" => s.orgs.dispatch(model, intent).await,
                    _ => s.people.dispatch(model, intent).await,
                }
            }
            other => Err(AppError::unknown_model(other)),
        }
    }
}

#[async_trait::async_trait]
impl Router for AppRouter {
    async fn dispatch(&self, model: &str, intent: Value) -> Result<Value, AppError> {
        if !is_known(model) {
            return Err(AppError::unknown_model(model));
        }
        // Every intent comes from something you did in a window (the UI has no timers of its own).
        // Past the limit, it's answered as signed out after the idle sign-out.
        let admitted = self.admit().await;
        if model == "session" {
            // serde's message can quote the value it refused, which may be the password.
            let intent = serde_json::from_value(intent)
                .map_err(|_| AppError::invalid_intent("That isn't a session intent."))?;
            return self.dispatch_session(intent).await;
        }
        if model == super::settings::MODEL_ID {
            self.0.settings.dispatch(decode(intent)?);
            return Ok(Value::Null);
        }
        let Some(ws) = self.workspace().filter(|_| admitted) else {
            return Err(AppError::not_signed_in());
        };
        route_workspace(&ws, model, intent).await
    }

    async fn asset(&self, kind: &str, id: &str) -> Option<(Vec<u8>, String)> {
        let ws = self.workspace()?;
        match kind {
            // DET-44, DET-48: through REST by id, the last 60 cached.
            "inline-image" => {
                let image = ws.0.images.image(id).await.ok()?;
                let mime = if image.mimetype.is_empty() {
                    itop_kit::LogImage::sniff(&image.data)
                        .map_or("application/octet-stream", |(m, _)| m)
                        .to_owned()
                } else {
                    image.mimetype
                };
                Some((image.data, mime))
            }
            // A composer image's bytes, from any list's drafts.
            "draft-image" => {
                let st = ws.lock();
                st.lists
                    .iter()
                    .flat_map(|l| l.draft_images.values().flatten())
                    .find(|im| im.id == id)
                    .map(|im| (im.data.clone(), im.mimetype.clone()))
            }
            _ => None,
        }
    }

    async fn native_event(&self, event: NativeEvent) {
        let admitted = event == NativeEvent::Launched || self.admit().await;
        let ws = self.workspace().filter(|_| admitted);
        match event {
            NativeEvent::Launched => {
                if !matches!(self.session().state, SessionState::SignedIn(_)) {
                    self.restore().await;
                }
            }
            // File ▸ New Ticket… (NEW-1): main window forward, New ticket as a sheet there.
            // The shell has already brought the main window forward.
            NativeEvent::MenuNewTicket => {
                if let Some(ws) = ws {
                    ws.request_new_ticket(NewTicketStart::default()).await;
                }
            }
            NativeEvent::MenuOpenMain => self.0.native.show_main_window(),
            // View ▸ My tickets … People (⌘1…5, KEY-2).
            NativeEvent::MenuSelectSection(index) => {
                if let (Some(ws), Some(&item)) = (ws, SidebarItem::ALL.get(index)) {
                    ws.shell_select(item).await;
                }
            }
            NativeEvent::PanelNewTicket => {
                if let Some(ws) = ws {
                    let _ = ws
                        .dispatch_menubar(super::menubar::MenuBarIntent::NewTicket)
                        .await;
                }
            }
            NativeEvent::PanelOpenMain => {
                if let Some(ws) = ws {
                    let _ = ws
                        .dispatch_menubar(super::menubar::MenuBarIntent::OpenMain)
                        .await;
                }
            }
            // ⌘R is the footer's Refresh button, which is disabled while My tickets reloads
            // (MB-16): nothing is queued then.
            NativeEvent::PanelRefresh => {
                if let Some(ws) = ws
                    && !ws.lock().lists[0].refreshing
                {
                    let _ = ws
                        .dispatch_menubar(super::menubar::MenuBarIntent::Refresh)
                        .await;
                }
            }
            NativeEvent::MainWindowHidden => {
                if let Some(ws) = ws {
                    ws.main_window_hidden();
                }
            }
            NativeEvent::ToggleSidebar => {
                if let Some(ws) = ws {
                    ws.shell_toggle_sidebar();
                }
            }
            NativeEvent::MainWindowShown => {
                if let Some(ws) = ws {
                    ws.main_window_shown();
                }
            }
            NativeEvent::PanelShown => {
                if let Some(ws) = ws {
                    ws.publish();
                }
            }
            NativeEvent::MenuCheckUpdates => {
                if let Some(ws) = ws {
                    ws.update_check(true).await;
                }
            }
            NativeEvent::ResolveWindowClosed => {
                if let Some(ws) = ws {
                    let _ = ws
                        .dispatch_resolve(
                            super::sheets::ResolveAt::Window,
                            super::sheets::ResolveSheetIntent::Close,
                        )
                        .await;
                }
            }
            // The New Ticket window's close button: no draft kept (NEW-21).
            NativeEvent::NewTicketWindowClosed => {
                if let Some(s) = ws.as_ref().and_then(|w| w.standalone()).cloned() {
                    let _ = s
                        .new_tickets
                        .dispatch("newTicket:window", serde_json::json!({"type": "dismiss"}))
                        .await;
                }
            }
        }
    }
}
