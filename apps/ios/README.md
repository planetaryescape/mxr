# mxr for iOS

The native iOS client connects to your `mxr` server over HTTPS and Server-Sent Events (SSE). It caches mail locally in SQLite with FTS5 search and queues offline actions until the server returns.

## Requirements

- macOS with Xcode 26 or later
- `xcodegen` installed (`brew install xcodegen`)
- A running `mxr` remote server (`mxr serve`) and an access key (`mxr serve key create`)

## Generate and run locally

1. Change to `apps/ios`.
2. Generate the Xcode project:

```bash
xcodegen generate
```

3. Open `Mxr.xcodeproj` in Xcode, or build from the terminal:

```bash
xcodebuild -project Mxr.xcodeproj -scheme Mxr -destination 'platform=iOS Simulator,name=iPhone 18 Pro' build
```

4. Launch the app. Enter your `mxr` server URL and paste an access key (`client_id:64-hex-secret`), or tap `Try with sample mail` to explore without a server.

## Run unit and UI tests

Run the unit tests (which decode 20 real daemon JSON fixtures, verify SQLite FTS5 caching, test HTML tracker stripping, and check design rules):

```bash
xcodebuild test -project Mxr.xcodeproj -scheme Mxr -destination 'platform=iOS Simulator,name=iPhone 18 Pro' -only-testing:MxrTests
```

Run the UI journey test:

```bash
xcodebuild test -project Mxr.xcodeproj -scheme Mxr -destination 'platform=iOS Simulator,name=iPhone 18 Pro' -only-testing:MxrUITests
```

## Ship to TestFlight

The release script registers the bundle identifier (`xyz.planetaryescape.Mxr`) when missing, archives a signed Release build, uploads the build to App Store Connect, attaches the beta release notes, and assigns the external beta group when configured.

Before the first upload, create the App record for `xyz.planetaryescape.Mxr` once in App Store Connect. Apple does not expose app record creation over the App Store Connect API.

Sign in to Xcode (Settings › Accounts) with an Apple account on the team before you release. The archive step and the App Store Connect calls use the API key, but the export step signs with Xcode's account, because the key cannot use cloud-managed distribution certificates.

Run the release script from the repository root:

```bash
ASC_KEY_ID=<key-id> \
ASC_ISSUER_ID=<issuer-id> \
ASC_KEY_PATH=/path/to/AuthKey_<key-id>.p8 \
node apps/ios/scripts/release.mjs "Short beta release notes for testers."
```

If you already built a signed archive and only want to upload that archive, set `RELEASE_STAMP=<timestamp>` and run `node apps/ios/scripts/release.mjs`.

## Push notifications

The iOS app delivers background notifications for new People messages, due items, and sign-in codes through `BGAppRefreshTask` as soon as you enable notifications in Settings.

To enable instant APNs push delivery from `mxr serve`, set these environment variables on the host running `mxr serve`:

- `MXR_APNS_KEY_PATH`: Path to your Apple APNs `.p8` private key file.
- `MXR_APNS_KEY_ID`: Your 10-character APNs Key ID.
- `MXR_APNS_TEAM_ID`: Your 10-character Apple Developer Team ID.
- `MXR_APNS_TOPIC`: Optional bundle identifier override. Defaults to the app bundle identifier registered by each phone.

## Architecture

- `Sources/MXCore/`: Keychain storage, typed API client, SSE event stream, SQLite WAL and FTS5 cache, outbox queue, HTML email canvas with tracker blocking, and bundled sample data.
- `Sources/MXDesign/`: Four themes (Dark, Light, Eclipse, Paper), a type factory that uses the system font for every role, two-stage swipe rows, Core Haptics, Low Tide canvas, and shared controls.
- `Sources/MXApp/`: Root app entry, URL handling, background refresh, the single-stack shell with its bottom bar (Boxes, Search, Compose), and state store.
- `Sources/MXFeatures/`: Onboarding, Inbox home, Boxes sheet, Screener, People, Person page, To do, Updates, Arrivals, Reading, Newsletter reader, Archive, Mailbox lists, Thread reader, Compose, Search, and Settings.
- [DESIGN_SPEC.md](DESIGN_SPEC.md): Full visual and interaction specification for iOS.
