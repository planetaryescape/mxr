import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { asc } from './asc.mjs';

const iosDir = join(import.meta.dirname, '..');
const readTrimmed = (path) => (existsSync(path) ? readFileSync(path, 'utf8').trim() : '');

const BUNDLE_ID = process.env.MXR_APP_BUNDLE_ID?.trim() || 'xyz.planetaryescape.Mxr';
const TEAM_ID =
  process.env.MXR_DEVELOPMENT_TEAM?.trim() ||
  process.env.ASC_TEAM_ID?.trim() ||
  readTrimmed(join(homedir(), '.config', 'botroom-release', 'team-id')) ||
  'WAVMJLFY95';
const GROUP = process.env.MXR_TESTFLIGHT_GROUP?.trim() || 'Personal';
const notes = process.argv[2];
if (!notes || /bug fixes and improvements/i.test(notes)) {
  throw new Error('Pass specific What to test notes.');
}

const out = join(iosDir, '.build', 'release');
mkdirSync(out, { recursive: true });
const stamp = process.env.RELEASE_STAMP ?? new Date().toISOString().replace(/[-:T]/g, '').slice(0, 12);
const reuse = Boolean(process.env.RELEASE_STAMP);

const git = (args) => execFileSync('git', args, { cwd: iosDir, encoding: 'utf8' }).trimEnd();
const commitFile = join(out, `Mxr-ios-${stamp}.commit`);
function assertCleanCheckout() {
  const changes = git(['status', '--porcelain', '--untracked-files=all', '--', ':/']);
  if (changes) {
    throw new Error(`Commit or remove these changes first, so the build matches its commit:\n${changes}`);
  }
}
const sourceCommit = (() => {
  if (reuse) {
    const recorded = readTrimmed(commitFile);
    if (!recorded) {
      throw new Error(`No source commit is recorded for build ${stamp}. Build it again without RELEASE_STAMP.`);
    }
    return recorded;
  }
  assertCleanCheckout();
  return git(['rev-parse', '--short=9', 'HEAD']);
})();
const testerNotes = `${notes}\n\nBuilt from commit ${sourceCommit}.`;

const issuerId =
  process.env.ASC_ISSUER_ID?.trim() ||
  readTrimmed(join(homedir(), '.config', 'botroom-release', 'asc-issuer-id'));
if (issuerId && !process.env.ASC_ISSUER_ID) process.env.ASC_ISSUER_ID = issuerId;

const authArgs = [
  '-allowProvisioningUpdates',
  '-authenticationKeyPath',
  process.env.ASC_KEY_PATH,
  '-authenticationKeyID',
  process.env.ASC_KEY_ID,
  '-authenticationKeyIssuerID',
  issuerId,
];

const env = { ...process.env, PATH: `/usr/bin:/bin:/usr/sbin:/sbin:${process.env.PATH}` };
const run = (cmd, args, extra = {}) =>
  execFileSync(cmd, args, { stdio: 'inherit', cwd: iosDir, env: { ...env, ...extra } });

const resolveBuildWrapper = () => {
  const configured = process.env.MXR_BUILD_WRAPPER;
  if (configured !== undefined) {
    const trimmed = configured.trim();
    if (!trimmed || trimmed.toLowerCase() === 'none') return [];
    return trimmed.split(/\s+/);
  }
  const probe = spawnSync('which', ['agent-work'], { env, stdio: 'ignore' });
  return probe.status === 0 ? ['agent-work', 'run', '--'] : [];
};
const buildWrapper = resolveBuildWrapper();
const runXcodebuild = (args, extra = {}) => {
  if (buildWrapper.length === 0) return run('xcodebuild', args, extra);
  return run(buildWrapper[0], [...buildWrapper.slice(1), 'xcodebuild', ...args], extra);
};
const must = (result, what) => {
  if (result.status >= 300) {
    throw new Error(`${what}: ${result.status} ${JSON.stringify(result.json?.errors ?? result.json)}`);
  }
  return result.json;
};

let bundle = must(await asc('GET', `/v1/bundleIds?filter[identifier]=${BUNDLE_ID}`), 'read bundle id').data[0];
if (!bundle) {
  bundle = must(
    await asc('POST', '/v1/bundleIds', {
      data: {
        type: 'bundleIds',
        attributes: { identifier: BUNDLE_ID, name: 'mxr', platform: 'UNIVERSAL' },
      },
    }),
    'register bundle id',
  ).data;
  console.log('Registered bundle ID:', BUNDLE_ID);
}

const app = must(await asc('GET', `/v1/apps?filter[bundleId]=${BUNDLE_ID}`), 'read app').data[0];
const archiveOnly = process.env.MXR_ARCHIVE_ONLY === '1';

if (!reuse) {
  run('xcodegen', ['generate']);
}

const internalOnly = process.env.MXR_APP_STORE_ELIGIBLE !== '1';
writeFileSync(
  join(out, 'ExportOptions.plist'),
  `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>method</key><string>app-store-connect</string>
  <key>destination</key><string>${app && !archiveOnly ? 'upload' : 'export'}</string>
  <key>teamID</key><string>${TEAM_ID}</string>
  <key>signingStyle</key><string>automatic</string>
  <key>manageAppVersionAndBuildNumber</key><false/>
  <key>uploadSymbols</key><true/>
  <key>testFlightInternalTestingOnly</key><${internalOnly ? 'true' : 'false'}/>
</dict></plist>`,
);

const archive = join(out, `Mxr-ios-${stamp}.xcarchive`);
if (!reuse) {
  runXcodebuild([
    'archive',
    '-project',
    'Mxr.xcodeproj',
    '-scheme',
    'Mxr',
    '-configuration',
    'Release',
    '-destination',
    'generic/platform=iOS',
    '-archivePath',
    archive,
    '-derivedDataPath',
    join(out, 'dd'),
    '-jobs',
    '5',
    '-skipPackagePluginValidation',
    'COMPILATION_CACHE_ENABLE_CACHING=YES',
    `MXR_DEVELOPMENT_TEAM=${TEAM_ID}`,
    `MXR_APP_BUNDLE_ID=${BUNDLE_ID}`,
    `CURRENT_PROJECT_VERSION=${stamp}`,
    ...authArgs,
  ]);
  assertCleanCheckout();
  if (git(['rev-parse', '--short=9', 'HEAD']) !== sourceCommit) {
    throw new Error(`The checkout moved off ${sourceCommit} during the archive. Build again from one commit.`);
  }
  writeFileSync(commitFile, `${sourceCommit}\n`);
}

if (!app) {
  throw new Error(
    `Archive built at ${archive}, but no App Store Connect app exists yet for ${BUNDLE_ID}. Create it once at https://appstoreconnect.apple.com/apps (New App, iOS, bundle ID ${BUNDLE_ID}), then rerun with RELEASE_STAMP=${stamp}.`,
  );
}

if (archiveOnly) {
  console.log('Archive built at', archive);
  process.exit(0);
}

runXcodebuild(
  [
    '-exportArchive',
    '-archivePath',
    archive,
    '-exportOptionsPlist',
    join(out, 'ExportOptions.plist'),
    '-exportPath',
    join(out, 'export-ios'),
    '-allowProvisioningUpdates',
  ],
  buildWrapper.length > 0 ? { AGENT_WORK_IDLE_SECONDS: '0' } : {},
);
console.log('Uploaded iOS build', stamp, 'from commit', sourceCommit);

const deadline = Date.now() + 60 * 60 * 1000;
let builds = [];
while (Date.now() < deadline) {
  builds = must(
    await asc('GET', `/v1/builds?filter[app]=${app.id}&filter[version]=${stamp}&include=preReleaseVersion&limit=10`),
    'read builds',
  ).data;
  if (builds.length >= 1 && builds.every((b) => b.attributes.processingState === 'VALID')) break;
  const failed = builds.find((b) => ['FAILED', 'INVALID'].includes(b.attributes.processingState));
  if (failed) throw new Error(`Build ${failed.id} is ${failed.attributes.processingState}`);
  console.log('Processing:', builds.map((b) => b.attributes.processingState).join(', ') || 'not visible yet');
  await new Promise((resolve) => setTimeout(resolve, 30_000));
}

if (!(builds.length >= 1 && builds.every((b) => b.attributes.processingState === 'VALID'))) {
  throw new Error('Build still processing after 60 minutes');
}

for (const build of builds) {
  const localizations = must(await asc('GET', `/v1/builds/${build.id}/betaBuildLocalizations`), 'read notes').data;
  const existing = localizations.find((l) => l.attributes.locale === 'en-GB') ?? localizations[0];
  if (existing) {
    must(
      await asc('PATCH', `/v1/betaBuildLocalizations/${existing.id}`, {
        data: { type: 'betaBuildLocalizations', id: existing.id, attributes: { whatsNew: testerNotes } },
      }),
      'update notes',
    );
  } else {
    must(
      await asc('POST', '/v1/betaBuildLocalizations', {
        data: {
          type: 'betaBuildLocalizations',
          attributes: { locale: 'en-GB', whatsNew: testerNotes },
          relationships: { build: { data: { type: 'builds', id: build.id } } },
        },
      }),
      'write notes',
    );
  }
}

let group = must(await asc('GET', `/v1/apps/${app.id}/betaGroups?limit=50`), 'read groups').data.find(
  (g) => g.attributes.name === GROUP,
);
if (group && !group.attributes.hasAccessToAllBuilds) {
  must(
    await asc('POST', `/v1/betaGroups/${group.id}/relationships/builds`, {
      data: builds.map((b) => ({ type: 'builds', id: b.id })),
    }),
    'add build to group',
  );
}
if (!group) {
  group = must(
    await asc('POST', '/v1/betaGroups', {
      data: {
        type: 'betaGroups',
        attributes: { name: GROUP, isInternalGroup: true, hasAccessToAllBuilds: true },
        relationships: { app: { data: { type: 'apps', id: app.id } } },
      },
    }),
    'create internal group',
  ).data;
  console.log('Created internal TestFlight group:', GROUP);
}
console.log(`TestFlight build ${stamp} is ready for ${GROUP}`);
