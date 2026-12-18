# mxr for iOS

The native iOS client connects to your `mxr` server over HTTPS and Server-Sent Events (SSE). It caches mail locally in SQLite with FTS5 search, queues offline actions until the server returns, shares content into Compose from other apps, and receives incoming-mail alerts over Apple Push Notifications (APNs).

## Requirements

- macOS with Xcode 26 or later (deployment target iOS 26.0, Swift 6 strict concurrency)
- `xcodegen` (`brew install xcodegen`)
- A running `mxr` remote gateway (`mxr serve`) and either an access key (`mxr serve key create`) or an approved pairing (`mxr serve pair approve`)

## Generate and run locally

1. Change to `apps/ios` and generate `Mxr.xcodeproj`:

```bash
cd apps/ios
xcodegen generate
```

2. Build the app for an iOS simulator:

```bash
xcodebuild -project Mxr.xcodeproj -scheme Mxr -destination 'platform=iOS Simulator,name=iPhone 18 Pro' build
```

3. Launch the app. Enter your `mxr` server URL and paste an access key (`client_id:64-hex-secret`), request pairing from the phone and approve it on your host, or tap `Try with sample mail` to explore without a server.

## Run unit and UI tests

Run `MxrTests` (15 tests across `MxrCoreTests` and `MxrDesignLintTests`, covering URL path encoding, Reading item decoding, optimistic mode updates, Todo due labels, `MXWhyHereLine.cleanReason`, `SharedComposeHandoff`, SQLite FTS5 caching, HTML tracker stripping, and design lint):

```bash
xcodebuild test -project Mxr.xcodeproj -scheme Mxr -destination 'platform=iOS Simulator,name=iPhone 18 Pro' -only-testing:MxrTests CODE_SIGNING_ALLOWED=NO SWIFT_TREAT_WARNINGS_AS_ERRORS=YES
```

Run the UI journey test:

```bash
xcodebuild test -project Mxr.xcodeproj -scheme Mxr -destination 'platform=iOS Simulator,name=iPhone 18 Pro' -only-testing:MxrUITests
```

## Share into Compose and attach files

The app embeds `MxrShareExtension` (`xyz.planetaryescape.Mxr.ShareExtension`), sharing App Group `group.xyz.planetaryescape.Mxr` (`Config/Mxr.entitlements` and `Config/MxrShareExtension.entitlements`).

When you share text, URLs, photos, videos, PDFs, or files from another iOS app into mxr, `ShareViewController` writes a staged manifest and copied files into the App Group container (`Sources/Shared/SharedComposeHandoff.swift`) and opens the main app at `mxr://share/<id>`. Inside Compose, the Attach menu offers `Choose files`, `Photo & video library`, and `Take photo`, uploading each attachment in three SHA-256 verified steps.

## Push notifications

The iOS app registers for APNs with the production `aps-environment` entitlement (`Config/Mxr.entitlements`) and falls back to `BGAppRefreshTask` (`xyz.planetaryescape.Mxr.refresh`) when notifications are enabled in Settings.

To enable instant APNs delivery from `mxr serve`, set these environment variables on the host running the gateway:

- `MXR_APNS_KEY_PATH`: Path to your Apple APNs `.p8` private key file (`0600`).
- `MXR_APNS_KEY_ID`: Your 10-character APNs Key ID.
- `MXR_APNS_TEAM_ID`: Your 10-character Apple Developer Team ID.
- `MXR_APNS_TOPIC`: Optional bundle identifier override. Defaults to the bundle ID registered by each phone.
- `MXR_APNS_DEVICES_PATH`: Optional path for the persisted device-token JSON file (`0600`). Defaults to `remote-push-devices.json` beside the daemon socket.

The remote gateway exposes `POST /api/v1/remote/push/register` and `DELETE /api/v1/remote/push/register` (authenticated with the client's native bearer token) and dispatches APNs notifications for `NewMessages`, `MessageUnsnoozed`, and `ReminderTriggered` daemon events (`crates/web/src/remote_push.rs`).

## Ship to TestFlight

Before the first upload, register both bundle IDs (`xyz.planetaryescape.Mxr` with Push Notifications and App Groups, and `xyz.planetaryescape.Mxr.ShareExtension` with App Groups) and create the App record once in App Store Connect. Apple does not expose App record creation over the App Store Connect API.

Run the release script from the repository root with specific tester notes:

```bash
ASC_KEY_ID=<key-id> \
ASC_ISSUER_ID=<issuer-id> \
ASC_KEY_PATH=/path/to/AuthKey_<key-id>.p8 \
node apps/ios/scripts/release.mjs "Short beta release notes for testers."
```

If you already built a signed archive and only want to upload it, set `RELEASE_STAMP=<timestamp>` and rerun `node apps/ios/scripts/release.mjs`.

When archiving and exporting on a remote Mac over SSH:

- Run `xcodebuild archive` and `xcodebuild -exportArchive` inside the logged-in Aqua GUI session (for example via a LaunchAgent runner); raw SSH fails `codesign` with `errSecInternalComponent` when the login keychain is locked.
- Put `/usr/bin` ahead of Homebrew in `PATH` (`PATH=/usr/bin:/bin:/usr/sbin:/sbin`) during `-exportArchive`, because Homebrew's `rsync` rejects macOS `rsync`'s `-E` (`--extended-attributes`) flag and aborts export with `Copy failed`.
- If your App Store Connect API key lacks cloud distribution signing permission, run `-allowProvisioningUpdates` with Xcode's signed-in Apple account and use the ASC API key for build polling and beta release notes.

## Architecture

- `Sources/Shared/`: App Group share-handoff staging (`SharedComposeHandoff.swift`) compiled into both `Mxr` and `MxrShareExtension`.
- `ShareExtension/`: iOS Share Extension (`ShareViewController.swift` and `Info.plist`).
- `Config/`: App and extension entitlements (`Mxr.entitlements`, `MxrShareExtension.entitlements`) and generated `Info.plist`.
- `Sources/MXCore/`: Keychain storage, typed API client (`MxrAPIClient.buildURL`), SSE event stream, SQLite WAL and FTS5 cache, outbox queue, HTML email canvas with tracker blocking, and bundled sample data.
- `Sources/MXDesign/`: Night Desk themes (Midnight, Light, Eclipse, Paper), Recursive variable font factory, directional two-stage swipe rows, Core Haptics, Low Tide canvas, and shared controls.
- `Sources/MXApp/`: Root app entry, `mxr://` and `mailto:` URL handling, background refresh, push registration, tab shell, and optimistic state store.
- `Sources/MXFeatures/`: Onboarding, Now, Messages, Person page, New sender screening, To do, Updates, Arrivals, Reading, Newsletter reader, Archive, Mailbox lists, Thread reader, Compose, Search, and Settings.
- [DESIGN_SPEC.md](DESIGN_SPEC.md): Full visual and interaction specification for iOS.
