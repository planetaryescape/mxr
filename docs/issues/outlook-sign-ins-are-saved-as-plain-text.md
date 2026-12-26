# Outlook sign-ins are saved as plain text

Status: open

mxr encrypts saved Gmail sign-ins, but not Outlook sign-ins. A person who gets
a copy of the file, from a backup or a lost disk without encryption, can use the
refresh token to reach the mailbox until it expires or is revoked.

## What mxr saves now

`OutlookAuth::save_tokens` in `core/provider-outlook/src/auth.rs` writes the
access token and the refresh token as readable JSON. There is one file for each
account:

| System | File |
| --- | --- |
| macOS | `~/Library/Application Support/mxr/tokens/<token-ref>.json` |
| Linux | `~/.local/share/mxr/tokens/<token-ref>.json` |

`MXR_DATA_DIR` or `MXR_TOKEN_DIR` can move the folder. On macOS and Linux the
file has mode `0600`, so other user accounts cannot read it. Root and programs
that run as the same user can.

`site/src/pages/privacy.md` tells people that these files are plain text.

## What the Gmail encryption already gives us

These parts are in `core/provider-gmail/src/`:

- `token_cipher.rs` encrypts and decrypts the file content with AES-256-GCM.
- `token_encryption.rs` creates the key and keeps it in the macOS Keychain or
  the Linux Secret Service.
- `auth_storage.rs` encrypts an old plain file when it loads it, and never
  overwrites a file that it cannot decrypt because the key store is locked.

They are private to the Gmail crate, and the key's service name is
`mxr-gmail-oauth-key`. Outlook needs them in a crate that both providers can
use. Existing Gmail files and keys must continue to work.

Outlook does not use the same storage interface as Gmail. `load_tokens` returns
the file content directly, so it needs its own handling for a locked key store
and a lost key. [The decision on Gmail token files](../code-decisions/providers.md)
explains both cases.

## Done when

- New Outlook sign-ins are encrypted, and mxr encrypts an existing plain file
  when it loads it. Nobody has to sign in again.
- A locked key store gives an error that mxr can retry. It does not sign the
  person out.
- A lost key asks for a new sign-in.
- A computer without a key store, or with `MXR_KEYCHAIN=off`, keeps the current
  plain file at mode `0600`.
- The privacy pages describe the new behaviour.
