use crate::handler::HandlerError;
use mxr_protocol::{
    CompanionAppData, CompanionAppIdData, CompanionAppStateData as AppState, ResponseData,
};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

const EMAIL_TODOS_SCRIPT: &str = concat!(
    "https://raw.githubusercontent.com/planetaryescape/mxr/v",
    env!("CARGO_PKG_VERSION"),
    "/clients/blood-todos/install.sh"
);
const EMAIL_TODOS_GUIDE: &str = "https://mxr.sh/guides/email-todos-app/";
const RAYCAST_GUIDE: &str = "https://mxr.sh/guides/raycast/";
const RAYCAST_STORE: &str = "https://www.raycast.com/bhekanik/mxr";
const INSTALL_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const SCRIPT_NOT_DOWNLOADED: i32 = 90;
const RUN_SCRIPT: &str =
    r#"script="$(curl -fsSL --max-time 60 "$1")" || exit 90; exec /bin/bash -c "$script""#;

#[derive(Clone)]
struct Computer {
    name: String,
    os: &'static str,
    arch: &'static str,
    home: PathBuf,
    app_folders: Vec<PathBuf>,
    binary_folder: PathBuf,
}

impl Computer {
    fn this_one() -> Self {
        let home = dirs::home_dir().unwrap_or_default();
        let chosen = std::env::var_os("EMAIL_TODOS_APP_DIR").map(PathBuf::from);
        Self {
            name: computer_name(&gethostname::gethostname().to_string_lossy()),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            app_folders: chosen
                .into_iter()
                .chain([PathBuf::from("/Applications"), home.join("Applications")])
                .collect(),
            binary_folder: std::env::var_os("EMAIL_TODOS_INSTALL_DIR")
                .filter(|folder| !folder.is_empty())
                .map_or_else(|| home.join(".local/bin"), PathBuf::from),
            home,
        }
    }

    fn has_app(&self, bundle: &str) -> bool {
        self.app_folders
            .iter()
            .any(|folder| folder.join(bundle).is_dir())
    }

    fn can_run(&self, app: CompanionAppIdData) -> bool {
        match app {
            CompanionAppIdData::EmailTodos => {
                matches!(
                    (self.os, self.arch),
                    ("macos", "aarch64") | ("linux", "x86_64")
                )
            }
            CompanionAppIdData::Raycast => self.os == "macos" && self.has_app("Raycast.app"),
        }
    }

    fn has_installed(&self, app: CompanionAppIdData) -> bool {
        match app {
            CompanionAppIdData::EmailTodos if self.os == "macos" => {
                self.has_app("Email To-Dos.app")
            }
            CompanionAppIdData::EmailTodos => self.binary_folder.join("email-todos").exists(),
            CompanionAppIdData::Raycast => raycast_extension_installed(&self.home),
        }
    }
}

#[cfg(any(target_os = "macos", test))]
fn raycast_extension_installed(home: &Path) -> bool {
    crate::loops::raycast_extension_installed(&home.join(".config/raycast/extensions"))
}

#[cfg(not(any(target_os = "macos", test)))]
const fn raycast_extension_installed(_home: &Path) -> bool {
    false
}

#[derive(Clone, Default)]
enum Attempt {
    #[default]
    None,
    Running,
    Failed(String),
}

pub(crate) struct CompanionApps {
    computer: Computer,
    email_todos_script: String,
    email_todos: Arc<Mutex<Attempt>>,
}

impl Default for CompanionApps {
    fn default() -> Self {
        Self::on(Computer::this_one(), EMAIL_TODOS_SCRIPT.into())
    }
}

impl CompanionApps {
    fn on(computer: Computer, email_todos_script: String) -> Self {
        Self {
            computer,
            email_todos_script,
            email_todos: Arc::default(),
        }
    }

    pub(crate) fn list(&self) -> ResponseData {
        let apps = [CompanionAppIdData::EmailTodos, CompanionAppIdData::Raycast]
            .into_iter()
            .filter(|app| self.computer.can_run(*app))
            .map(|app| self.describe(app))
            .collect();
        ResponseData::CompanionApps {
            computer: self.computer.name.clone(),
            apps,
        }
    }

    fn describe(&self, app: CompanionAppIdData) -> CompanionAppData {
        let attempt = match app {
            CompanionAppIdData::EmailTodos => lock(&self.email_todos).clone(),
            CompanionAppIdData::Raycast => Attempt::None,
        };
        let installed = self.computer.has_installed(app);
        let (state, problem) = match attempt {
            Attempt::Running => (AppState::Installing, None),
            _ if installed => (AppState::Installed, None),
            Attempt::Failed(problem) => (AppState::Failed, Some(problem)),
            Attempt::None => (AppState::NotInstalled, None),
        };
        let (name, description, guide_url, store_url) = match app {
            CompanionAppIdData::EmailTodos => (
                "Email To-Dos",
                "A small window for the tasks and important email that need you.",
                EMAIL_TODOS_GUIDE,
                None,
            ),
            CompanionAppIdData::Raycast => (
                "mxr for Raycast",
                "Read, search and answer your email from Raycast.",
                RAYCAST_GUIDE,
                Some(RAYCAST_STORE.to_string()),
            ),
        };
        CompanionAppData {
            id: app,
            name: name.into(),
            description: description.into(),
            state,
            problem,
            guide_url: guide_url.into(),
            store_url,
        }
    }

    pub(crate) fn install(&self, app: CompanionAppIdData) -> Result<ResponseData, HandlerError> {
        if !self.computer.can_run(app) {
            return Err(HandlerError::InvalidRequest(
                "This app is not available for this computer.".into(),
            ));
        }
        if app == CompanionAppIdData::Raycast {
            return Err(HandlerError::InvalidRequest(format!(
                "Raycast installs its extensions from its own store. Open {RAYCAST_STORE}"
            )));
        }
        {
            let mut attempt = lock(&self.email_todos);
            if matches!(*attempt, Attempt::Running) || self.computer.has_installed(app) {
                drop(attempt);
                return Ok(self.list());
            }
            *attempt = Attempt::Running;
        }
        let attempt = self.email_todos.clone();
        let computer = self.computer.clone();
        let script = self.email_todos_script.clone();
        tokio::spawn(async move {
            let result = run_script(&script, &computer.home).await;
            *lock(&attempt) = match result {
                Ok(()) if computer.has_installed(app) => Attempt::None,
                Ok(()) => Attempt::Failed(not_finished()),
                Err(problem) => Attempt::Failed(problem),
            };
        });
        Ok(self.list())
    }
}

fn computer_name(host: &str) -> String {
    host.trim_end_matches(".local").into()
}

fn lock(attempt: &Mutex<Attempt>) -> std::sync::MutexGuard<'_, Attempt> {
    attempt.lock().unwrap_or_else(PoisonError::into_inner)
}

fn not_finished() -> String {
    "The install did not finish. Try again, or follow the guide to install it yourself.".into()
}

async fn run_script(url: &str, home: &Path) -> Result<(), String> {
    let output = tokio::process::Command::new("/bin/bash")
        .args(["-c", RUN_SCRIPT, "mxr", url])
        .env("HOME", home)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = match tokio::time::timeout(INSTALL_TIMEOUT, output).await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => {
            tracing::warn!(%error, "could not start the Email To-Dos installer");
            return Err(not_finished());
        }
        Err(_) => {
            tracing::warn!("the Email To-Dos installer took too long");
            return Err(not_finished());
        }
    };
    if output.status.success() {
        return Ok(());
    }
    tracing::warn!(
        status = %output.status,
        stderr = %String::from_utf8_lossy(&output.stderr),
        "the Email To-Dos installer failed"
    );
    if output.status.code() == Some(SCRIPT_NOT_DOWNLOADED) {
        return Err(
            "mxr could not download the installer. Check your internet connection, then try again."
                .into(),
        );
    }
    Err(not_finished())
}

#[cfg(test)]
mod tests {
    #![expect(clippy::panic, reason = "unit tests assert enum variants directly")]

    use super::*;

    struct Fixture {
        folder: tempfile::TempDir,
        os: &'static str,
        arch: &'static str,
    }

    impl Fixture {
        fn new(os: &'static str, arch: &'static str) -> Self {
            Self {
                folder: tempfile::tempdir().unwrap(),
                os,
                arch,
            }
        }

        fn add(&self, folder: &str) {
            std::fs::create_dir_all(self.folder.path().join(folder)).unwrap();
        }

        fn apps(&self, script: Option<&str>) -> CompanionApps {
            let path = self.folder.path().join("install.sh");
            if let Some(script) = script {
                std::fs::write(&path, script).unwrap();
            }
            let computer = Computer {
                name: "studio".into(),
                os: self.os,
                arch: self.arch,
                home: self.folder.path().to_path_buf(),
                app_folders: vec![self.folder.path().join("Applications")],
                binary_folder: self.folder.path().join("chosen"),
            };
            CompanionApps::on(computer, format!("file://{}", path.display()))
        }
    }

    fn listed(apps: &CompanionApps) -> Vec<CompanionAppData> {
        match apps.list() {
            ResponseData::CompanionApps { computer, apps } => {
                assert_eq!(computer, "studio");
                apps
            }
            other => panic!("unexpected response: {other:?}"),
        }
    }

    async fn after_install(apps: &CompanionApps) -> CompanionAppData {
        apps.install(CompanionAppIdData::EmailTodos).unwrap();
        for _ in 0..500 {
            let app = listed(apps).remove(0);
            if app.state != AppState::Installing {
                return app;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the install never ended");
    }

    #[test]
    fn the_computer_is_named_as_its_owner_knows_it() {
        assert_eq!(computer_name("studio.local"), "studio");
        assert_eq!(computer_name("mail.example.net"), "mail.example.net");
    }

    #[test]
    fn only_apps_with_a_published_build_for_the_computer_are_listed() {
        use CompanionAppIdData::{EmailTodos, Raycast};
        for (os, arch, has_raycast, expected) in [
            ("macos", "aarch64", true, vec![EmailTodos, Raycast]),
            ("macos", "aarch64", false, vec![EmailTodos]),
            ("macos", "x86_64", true, vec![Raycast]),
            ("macos", "x86_64", false, vec![]),
            ("linux", "x86_64", false, vec![EmailTodos]),
            ("linux", "aarch64", false, vec![]),
        ] {
            let fixture = Fixture::new(os, arch);
            if has_raycast {
                fixture.add("Applications/Raycast.app");
            }
            let ids: Vec<_> = listed(&fixture.apps(None))
                .iter()
                .map(|app| app.id)
                .collect();
            assert_eq!(ids, expected, "{os} {arch} raycast={has_raycast}");
        }
    }

    #[test]
    fn apps_that_are_already_there_are_installed() {
        let fixture = Fixture::new("macos", "aarch64");
        fixture.add("Applications/Raycast.app");
        fixture.add("Applications/Email To-Dos.app");
        fixture.add(".config/raycast/extensions/mxr");
        std::fs::write(
            fixture
                .folder
                .path()
                .join(".config/raycast/extensions/mxr/package.json"),
            r#"{"name":"mxr","author":"bhekanik"}"#,
        )
        .unwrap();
        for app in listed(&fixture.apps(None)) {
            assert_eq!(app.state, AppState::Installed, "{}", app.name);
        }
    }

    #[tokio::test]
    async fn a_finished_install_shows_as_installed() {
        let fixture = Fixture::new("macos", "aarch64");
        let apps = fixture.apps(Some(r#"mkdir -p "$HOME/Applications/Email To-Dos.app""#));
        assert_eq!(listed(&apps)[0].state, AppState::NotInstalled);

        let app = after_install(&apps).await;

        assert_eq!((app.state, app.problem), (AppState::Installed, None));
    }

    #[tokio::test]
    async fn an_install_in_progress_is_not_started_twice() {
        let fixture = Fixture::new("linux", "x86_64");
        let apps = fixture.apps(Some(
            r#"echo run >> "$HOME/runs"; sleep 1; mkdir -p "$HOME/chosen"; touch "$HOME/chosen/email-todos""#,
        ));
        apps.install(CompanionAppIdData::EmailTodos).unwrap();
        assert_eq!(listed(&apps)[0].state, AppState::Installing);

        assert_eq!(after_install(&apps).await.state, AppState::Installed);

        apps.install(CompanionAppIdData::EmailTodos).unwrap();
        let runs = std::fs::read_to_string(fixture.folder.path().join("runs")).unwrap();
        assert_eq!(runs, "run\n");
    }

    #[tokio::test]
    async fn a_failed_install_says_what_to_do_and_can_be_tried_again() {
        let fixture = Fixture::new("macos", "aarch64");
        for (script, advice) in [
            (None, "Check your internet connection"),
            (Some("exit 1"), "follow the guide"),
            (Some("exit 0"), "follow the guide"),
        ] {
            let app = after_install(&fixture.apps(script)).await;
            assert_eq!(app.state, AppState::Failed, "{script:?}");
            let problem = app.problem.unwrap();
            assert!(problem.contains(advice), "{script:?}: {problem}");
        }

        let apps = fixture.apps(Some("exit 1"));
        after_install(&apps).await;
        fixture.apps(Some(r#"mkdir -p "$HOME/Applications/Email To-Dos.app""#));
        assert_eq!(after_install(&apps).await.state, AppState::Installed);
    }

    #[test]
    fn mxr_does_not_install_store_apps_or_apps_for_other_computers() {
        let fixture = Fixture::new("macos", "x86_64");
        let apps = fixture.apps(None);
        assert!(apps.install(CompanionAppIdData::EmailTodos).is_err());
        assert!(apps.install(CompanionAppIdData::Raycast).is_err());
        fixture.add("Applications/Raycast.app");
        let error = apps.install(CompanionAppIdData::Raycast).unwrap_err();
        assert!(
            matches!(error, HandlerError::InvalidRequest(message) if message.contains(RAYCAST_STORE))
        );
    }
}
