# iOS release.mjs cannot sign with its App Store Connect key

**Status:** fixed on branch `t3/mxr-ios-phone-first` · **Found:** 2026-12-17, first mxr TestFlight upload ·
**Source:** `apps/ios/scripts/release.mjs` on branch `t3/mxr-ios-mail-app`
at `e038bcd94`

`release.mjs` passes the API key `6XRTFKFTZ8` to `xcodebuild -exportArchive`.
The export fails with two errors:

- `Cloud signing permission error: You haven't been given access to
  cloud-managed distribution certificates.`
- `No profiles for 'xyz.planetaryescape.Mxr' were found.`

The team has three Apple Distribution certificates, but none of their private
keys are in the Hume keychain, and that key cannot use cloud signing.

Running the same export without the `-authenticationKey*` arguments signs
with the Apple account in Xcode, and that works on Hume. Build `202612170639`
reached TestFlight that way.

## The fix

Choose one:

- Drop the API key arguments from the export step only, so Xcode's account
  signs. Keep the key for the App Store Connect API calls.
- Use a key with the Admin role, or give a key access to cloud-managed
  distribution certificates in Users and Access.

## Fixed: the export step signs with Xcode's account

`release.mjs` now passes only `-allowProvisioningUpdates` to
`-exportArchive`. The archive step and the App Store Connect API calls keep
the key. Hume needs an Apple account signed in to Xcode for the export.
