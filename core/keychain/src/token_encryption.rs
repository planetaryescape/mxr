use std::time::Duration;

pub const KEY_LEN: usize = 32;
const KEY_ACCOUNT: &str = "token-key";
const STORE_TIMEOUT: Duration = Duration::from_secs(15);

pub type TokenKey = [u8; KEY_LEN];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKeyError {
    Missing,
    Disabled,
    Unavailable(String),
}

impl std::fmt::Display for TokenKeyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => formatter.write_str("the key is not in the system secret store"),
            Self::Disabled => {
                formatter.write_str("the system secret store is turned off by MXR_KEYCHAIN=off")
            }
            Self::Unavailable(reason) => write!(
                formatter,
                "the system secret store is locked or not reachable ({reason})"
            ),
        }
    }
}

pub trait TokenKeyStore: Send + Sync {
    fn read(&self) -> Result<TokenKey, TokenKeyError>;
    fn create(&self, key: &TokenKey) -> Result<(), TokenKeyError>;
}

pub fn read_or_create(store: &dyn TokenKeyStore) -> Result<TokenKey, TokenKeyError> {
    match store.read() {
        Err(TokenKeyError::Missing) => {}
        result => return result,
    }
    let mut key = [0; KEY_LEN];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut key)
        .map_err(|_| TokenKeyError::Unavailable("no random numbers".into()))?;
    store.create(&key)?;
    store.read().map_err(|error| match error {
        TokenKeyError::Missing => TokenKeyError::Unavailable("the new key was not kept".into()),
        error => error,
    })
}

pub struct SystemTokenKeyStore {
    service: String,
    label: &'static str,
}

pub fn keychain_disabled() -> bool {
    std::env::var("MXR_KEYCHAIN").is_ok_and(|value| value.eq_ignore_ascii_case("off"))
}

impl SystemTokenKeyStore {
    pub fn new(keychain_service: &str, label: &'static str) -> Self {
        Self {
            service: format!("{keychain_service}-key"),
            label,
        }
    }
}

impl TokenKeyStore for SystemTokenKeyStore {
    fn read(&self) -> Result<TokenKey, TokenKeyError> {
        if keychain_disabled() {
            return Err(TokenKeyError::Disabled);
        }
        decode_key(&platform::read(&self.service)?)
    }

    fn create(&self, key: &TokenKey) -> Result<(), TokenKeyError> {
        if keychain_disabled() {
            return Err(TokenKeyError::Disabled);
        }
        platform::create(&self.service, self.label, &encode_key(key))
    }
}

fn encode_key(key: &TokenKey) -> String {
    key.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn decode_key(text: &str) -> Result<TokenKey, TokenKeyError> {
    let invalid = || TokenKeyError::Unavailable("the stored key is not valid".into());
    let text = text.trim();
    if text.len() != KEY_LEN * 2 || !text.is_ascii() {
        return Err(invalid());
    }
    let mut key = [0; KEY_LEN];
    for (index, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).map_err(|_| invalid())?;
    }
    Ok(key)
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{TokenKeyError, KEY_ACCOUNT, STORE_TIMEOUT};
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    const SECURITY: &str = "/usr/bin/security";
    const EXIT_NOT_FOUND: i32 = 44;
    const EXIT_DUPLICATE: i32 = 45;

    pub(super) fn read(service: &str) -> Result<String, TokenKeyError> {
        let (code, output) = run(
            Command::new(SECURITY).args([
                "find-generic-password",
                "-a",
                KEY_ACCOUNT,
                "-s",
                service,
                "-w",
            ]),
            "",
        )?;
        match code {
            Some(0) => Ok(output),
            Some(EXIT_NOT_FOUND) => Err(TokenKeyError::Missing),
            code => Err(failed(code)),
        }
    }

    pub(super) fn create(service: &str, label: &str, key: &str) -> Result<(), TokenKeyError> {
        if service.contains(['\'', '\\', '\n', '\r']) {
            return Err(TokenKeyError::Unavailable(
                "the instance name has characters the keychain tool cannot take".into(),
            ));
        }
        let input =
            format!("add-generic-password -a {KEY_ACCOUNT} -s '{service}' -l '{label}' -w {key}\n");
        match run(Command::new(SECURITY).arg("-i"), &input)?.0 {
            Some(0 | EXIT_DUPLICATE) => Ok(()),
            code => Err(failed(code)),
        }
    }

    fn failed(code: Option<i32>) -> TokenKeyError {
        TokenKeyError::Unavailable(code.map_or_else(
            || "macOS keychain tool was stopped".into(),
            |code| format!("macOS keychain error {code}"),
        ))
    }

    fn run(command: &mut Command, input: &str) -> Result<(Option<i32>, String), TokenKeyError> {
        let unavailable = |error: std::io::Error| TokenKeyError::Unavailable(error.to_string());
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(unavailable)?;
        let written = child
            .stdin
            .take()
            .map_or(Ok(()), |mut stdin| stdin.write_all(input.as_bytes()));
        let deadline = Instant::now() + STORE_TIMEOUT;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(unavailable)? {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(TokenKeyError::Unavailable("no answer in time".into()));
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        if status.success() {
            written.map_err(unavailable)?;
        }
        let mut output = String::new();
        if let Some(mut stdout) = child.stdout.take() {
            stdout.read_to_string(&mut output).map_err(unavailable)?;
        }
        Ok((status.code(), output))
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::{TokenKeyError, KEY_ACCOUNT, STORE_TIMEOUT};

    pub(super) fn read(service: &str) -> Result<String, TokenKeyError> {
        with_entry(service, |entry| entry.get_password())
    }

    pub(super) fn create(service: &str, _label: &str, key: &str) -> Result<(), TokenKeyError> {
        let key = key.to_string();
        with_entry(service, move |entry| entry.set_password(&key))
    }

    fn with_entry<T: Send + 'static>(
        service: &str,
        operation: impl FnOnce(keyring::Entry) -> Result<T, keyring::Error> + Send + 'static,
    ) -> Result<T, TokenKeyError> {
        let service = service.to_string();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = keyring::Entry::new(&service, KEY_ACCOUNT).and_then(operation);
            let _ = sender.send(result);
        });
        match receiver.recv_timeout(STORE_TIMEOUT) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(keyring::Error::NoEntry)) => Err(TokenKeyError::Missing),
            Ok(Err(error)) => Err(TokenKeyError::Unavailable(error.to_string())),
            Err(_) => Err(TokenKeyError::Unavailable("no answer in time".into())),
        }
    }
}

#[cfg(any(test, feature = "test-util"))]
pub mod test_store {
    use super::{TokenKey, TokenKeyError, TokenKeyStore};
    use std::sync::{Mutex, PoisonError};

    pub struct FakeKeyStore(Mutex<Result<TokenKey, TokenKeyError>>);

    impl FakeKeyStore {
        pub fn failing(error: TokenKeyError) -> std::sync::Arc<Self> {
            std::sync::Arc::new(Self(Mutex::new(Err(error))))
        }

        pub fn replace(&self, state: Result<TokenKey, TokenKeyError>) {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = state;
        }
    }

    impl TokenKeyStore for FakeKeyStore {
        fn read(&self) -> Result<TokenKey, TokenKeyError> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        fn create(&self, key: &TokenKey) -> Result<(), TokenKeyError> {
            let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if *state == Err(TokenKeyError::Missing) {
                *state = Ok(*key);
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )]

    use super::test_store::FakeKeyStore;
    use super::*;

    #[test]
    fn a_created_key_is_kept_and_reused() {
        let store = FakeKeyStore::failing(TokenKeyError::Missing);
        let key = read_or_create(store.as_ref()).unwrap();
        assert_ne!(key, [0; KEY_LEN]);
        assert_eq!(read_or_create(store.as_ref()).unwrap(), key);
        assert_eq!(decode_key(&encode_key(&key)).unwrap(), key);
    }

    #[test]
    fn a_store_that_drops_the_new_key_is_unavailable() {
        struct Forgetful;
        impl TokenKeyStore for Forgetful {
            fn read(&self) -> Result<TokenKey, TokenKeyError> {
                Err(TokenKeyError::Missing)
            }
            fn create(&self, _: &TokenKey) -> Result<(), TokenKeyError> {
                Ok(())
            }
        }
        assert!(matches!(
            read_or_create(&Forgetful),
            Err(TokenKeyError::Unavailable(_))
        ));
    }

    #[test]
    fn a_damaged_key_is_not_treated_as_missing() {
        for text in ["", "abc", &"zz".repeat(KEY_LEN), &"é".repeat(KEY_LEN)] {
            assert!(matches!(
                decode_key(text),
                Err(TokenKeyError::Unavailable(_))
            ));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "uses the real macOS keychain"]
    fn macos_real_keychain_round_trip() {
        let store = SystemTokenKeyStore::new(
            &format!("mxr-test-{}", std::process::id()),
            "mxr test token key",
        );
        assert_eq!(store.read(), Err(TokenKeyError::Missing));
        let key = read_or_create(&store).unwrap();
        store.create(&[7; KEY_LEN]).unwrap();
        let read_back = store.read();
        let _ = std::process::Command::new("/usr/bin/security")
            .args(["delete-generic-password", "-a", KEY_ACCOUNT, "-s"])
            .arg(&store.service)
            .output();
        assert_eq!(read_back, Ok(key));
    }
}
