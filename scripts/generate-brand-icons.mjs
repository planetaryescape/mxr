import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');

function terminalMailMark({
  bgTop,
  bgBottom,
  shellTop,
  shellBottom,
  shellOpacity = 1,
  shellStroke,
  flapStroke,
  promptTop,
  promptBottom,
  cursorFill,
  dotFill,
  mode = 'full',
  scale = 1,
  small = false,
  innerRimOpacity = 0.1,
  idPrefix = 'm',
}) {
  const isSquircle = mode === 'macos' || mode === 'raycast' || mode === 'pwa';
  const transparent = mode === 'transparent';

  let inset = 0;
  let rx = 0;
  let shadow = '';
  if (mode === 'macos') {
    inset = small ? 4 : 9.6;
    rx = small ? 24 : 22.8;
    if (!small) {
      shadow = `
        <filter id="${idPrefix}-sh" x="-15%" y="-12%" width="130%" height="134%">
          <feDropShadow dx="0" dy="3.2" stdDeviation="3.4" flood-color="#02060d" flood-opacity="0.46"/>
        </filter>`;
    }
  } else if (mode === 'raycast') {
    inset = 6.5;
    rx = 24;
  } else if (mode === 'pwa') {
    inset = 0;
    rx = 26;
  }

  const boxSize = 120 - inset * 2;
  const cx = 60;
  const cy = 60;

  const shellStrokeW = small ? 4.8 : 2.9;
  const flapStrokeW = small ? 5.2 : 3.0;
  const promptW = small ? 11.5 : 8.6;
  const cursorH = small ? 10 : 7.6;
  const cursorY = small ? 68.5 : 69.5;
  const cursorW = small ? 28 : 26;
  const dotR = small ? 5.2 : 4.7;

  const packetGroup = `
    <g transform="translate(${cx} ${cy}) scale(${scale}) translate(${-cx} ${-cy})">
      <rect x="16" y="25" width="88" height="70" rx="14" fill="url(#${idPrefix}-shell)" fill-opacity="${shellOpacity}"/>
      <g clip-path="url(#${idPrefix}-pkt)">
        <path d="M16 27.5 L60 58.5 L104 27.5" fill="none" stroke="${flapStroke}" stroke-width="${flapStrokeW}" stroke-linecap="round" stroke-linejoin="round"/>
      </g>
      <rect x="16" y="25" width="88" height="70" rx="14" fill="none" stroke="${shellStroke}" stroke-width="${shellStrokeW}"/>
      ${small || innerRimOpacity === 0 ? '' : `<rect x="17.6" y="26.6" width="84.8" height="66.8" rx="12.5" fill="none" stroke="#9ad8ff" stroke-opacity="${innerRimOpacity}" stroke-width="1"/>`}
      <path d="M32 50 L49.5 63 L32 76" fill="none" stroke="url(#${idPrefix}-prompt)" stroke-width="${promptW}" stroke-linecap="round" stroke-linejoin="round"/>
      <rect x="58.5" y="${cursorY}" width="${cursorW}" height="${cursorH}" rx="${cursorH / 2}" fill="${cursorFill}"/>
      <circle cx="60" cy="58.5" r="${dotR}" fill="${dotFill}"/>
    </g>`;

  const bgRect = transparent
    ? ''
    : `
      <rect x="${inset}" y="${inset}" width="${boxSize}" height="${boxSize}" rx="${rx}" fill="url(#${idPrefix}-bg)"/>
      ${isSquircle && !small ? `<rect x="${inset + 0.75}" y="${inset + 0.75}" width="${boxSize - 1.5}" height="${boxSize - 1.5}" rx="${Math.max(0, rx - 0.75)}" fill="none" stroke="#c8e4ff" stroke-opacity="0.14" stroke-width="1.2"/>` : ''}`;

  const clipDef = isSquircle
    ? `<clipPath id="${idPrefix}-clip"><rect x="${inset}" y="${inset}" width="${boxSize}" height="${boxSize}" rx="${rx}"/></clipPath>`
    : '';

  const content = isSquircle
    ? `<g ${shadow ? `filter="url(#${idPrefix}-sh)"` : ''}>
        <g clip-path="url(#${idPrefix}-clip)">
          ${bgRect}
          ${packetGroup}
        </g>
       </g>`
    : `${bgRect}${packetGroup}`;

  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 120">
  <defs>
    <linearGradient id="${idPrefix}-bg" x1="0" y1="0" x2="0.4" y2="1">
      <stop offset="0%" stop-color="${bgTop}"/>
      <stop offset="100%" stop-color="${bgBottom}"/>
    </linearGradient>
    <linearGradient id="${idPrefix}-shell" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="${shellTop}"/>
      <stop offset="100%" stop-color="${shellBottom}"/>
    </linearGradient>
    <linearGradient id="${idPrefix}-prompt" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="${promptTop}"/>
      <stop offset="100%" stop-color="${promptBottom}"/>
    </linearGradient>
    <clipPath id="${idPrefix}-pkt">
      <rect x="16" y="25" width="88" height="70" rx="14"/>
    </clipPath>
    ${clipDef}
    ${shadow}
  </defs>
  ${content}
</svg>
`;
}

const brandDarkPalette = {
  bgTop: '#142133',
  bgBottom: '#070d16',
  shellTop: '#1f2e44',
  shellBottom: '#101927',
  shellStroke: '#435e82',
  flapStroke: '#4f719c',
  promptTop: '#6ce0ff',
  promptBottom: '#2885f5',
  cursorFill: '#f4f9fc',
  dotFill: '#ffd166',
};

const iosDarkPalette = {
  ...brandDarkPalette,
  mode: 'transparent',
  shellTop: '#1c2b40',
  shellBottom: '#101826',
  shellOpacity: 0.28,
  shellStroke: '#4c6d96',
  flapStroke: '#577dab',
  promptTop: '#6ce0ff',
  promptBottom: '#43b7fa',
  cursorFill: '#d0dce8',
  dotFill: '#f8ca65',
  innerRimOpacity: 0.08,
};

const iosTintedPalette = {
  bgTop: '#141414',
  bgBottom: '#0c0c0c',
  mode: 'transparent',
  shellTop: '#2a2a2a',
  shellBottom: '#1c1c1c',
  shellOpacity: 0,
  shellStroke: '#9c9c9c',
  flapStroke: '#808080',
  promptTop: '#e6e6e6',
  promptBottom: '#d4d4d4',
  cursorFill: '#c2c2c2',
  dotFill: '#f2f2f2',
  innerRimOpacity: 0,
};

const iosEclipsePalette = {
  bgTop: '#14111e',
  bgBottom: '#06050a',
  shellTop: '#211c30',
  shellBottom: '#13101c',
  shellStroke: '#523e6b',
  flapStroke: '#6b518c',
  promptTop: '#f5b2ee',
  promptBottom: '#d97fd0',
  cursorFill: '#e4e2ec',
  dotFill: '#f8ca65',
  innerRimOpacity: 0.08,
};

const iosPaperPalette = {
  bgTop: '#f8f5f2',
  bgBottom: '#ede6dc',
  shellTop: '#2c251d',
  shellBottom: '#1e1913',
  shellStroke: '#473d30',
  flapStroke: '#6b5c4b',
  promptTop: '#f3986c',
  promptBottom: '#d95d2b',
  cursorFill: '#f8f5f2',
  dotFill: '#f5b544',
  innerRimOpacity: 0.06,
};

const faviconSvg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" role="img" aria-label="mxr">
  <defs>
    <clipPath id="pkt"><rect x="3" y="5.5" width="26" height="21" rx="4.2"/></clipPath>
  </defs>
  <rect width="32" height="32" rx="7" fill="#09121e"/>
  <rect x="3" y="5.5" width="26" height="21" rx="4.2" fill="#182538"/>
  <g clip-path="url(#pkt)">
    <path d="M3 6.4 L16 15.3 L29 6.4" fill="none" stroke="#5476a3" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>
  </g>
  <rect x="3" y="5.5" width="26" height="21" rx="4.2" fill="none" stroke="#47648a" stroke-width="1.5"/>
  <path d="M8.1 13.1 L13.6 17.1 L8.1 21.1" fill="none" stroke="#57d5ff" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"/>
  <rect x="16" y="18.8" width="8.2" height="2.9" rx="1.45" fill="#f4f9fc"/>
  <circle cx="16" cy="15.3" r="1.45" fill="#ffd166"/>
</svg>
`;

function renderPng(svg, width, height, outPath) {
  mkdirSync(dirname(outPath), { recursive: true });
  const png = execFileSync(
    'rsvg-convert',
    ['-w', String(width), '-h', String(height), '-f', 'png'],
    { input: svg, maxBuffer: 32 * 1024 * 1024 },
  );
  writeFileSync(outPath, png);
  return png;
}

function writeIcns(entries, outPath) {
  const chunks = entries.map(({ type, data }) => {
    const header = Buffer.alloc(8);
    header.write(type, 0, 4, 'ascii');
    header.writeUInt32BE(data.length + 8, 4);
    return Buffer.concat([header, data]);
  });
  const totalLen = 8 + chunks.reduce((sum, c) => sum + c.length, 0);
  const fileHeader = Buffer.alloc(8);
  fileHeader.write('icns', 0, 4, 'ascii');
  fileHeader.writeUInt32BE(totalLen, 4);
  mkdirSync(dirname(outPath), { recursive: true });
  writeFileSync(outPath, Buffer.concat([fileHeader, ...chunks]));
}

renderPng(
  terminalMailMark({ ...brandDarkPalette, mode: 'full', scale: 1.0, idPrefix: 'ios-any' }),
  1024,
  1024,
  join(root, 'clients/ios/Resources/Assets.xcassets/AppIcon.appiconset/AppIcon-Any.png'),
);
renderPng(
  terminalMailMark({ ...iosDarkPalette, scale: 1.0, idPrefix: 'ios-dark' }),
  1024,
  1024,
  join(root, 'clients/ios/Resources/Assets.xcassets/AppIcon.appiconset/AppIcon-Dark.png'),
);
renderPng(
  terminalMailMark({ ...iosTintedPalette, scale: 1.0, idPrefix: 'ios-tinted' }),
  1024,
  1024,
  join(root, 'clients/ios/Resources/Assets.xcassets/AppIcon.appiconset/AppIcon-Tinted.png'),
);
renderPng(
  terminalMailMark({ ...iosEclipsePalette, mode: 'full', scale: 1.0, idPrefix: 'ios-eclipse' }),
  1024,
  1024,
  join(root, 'clients/ios/Resources/Assets.xcassets/AppIconEclipse.appiconset/AppIconEclipse.png'),
);
renderPng(
  terminalMailMark({ ...iosPaperPalette, mode: 'full', scale: 1.0, idPrefix: 'ios-paper' }),
  1024,
  1024,
  join(root, 'clients/ios/Resources/Assets.xcassets/AppIconPaper.appiconset/AppIconPaper.png'),
);

const macLargeSvg = terminalMailMark({ ...brandDarkPalette, mode: 'macos', scale: 0.84, idPrefix: 'mac-lg' });
const macSmallSvg = terminalMailMark({ ...brandDarkPalette, mode: 'macos', scale: 0.9, small: true, idPrefix: 'mac-sm' });

const png32 = renderPng(macSmallSvg, 32, 32, join(root, 'clients/desktop/src-tauri/icons/32x32.png'));
const png64 = execFileSync('rsvg-convert', ['-w', '64', '-h', '64', '-f', 'png'], { input: macSmallSvg });
const png128 = renderPng(macLargeSvg, 128, 128, join(root, 'clients/desktop/src-tauri/icons/128x128.png'));
const png256 = renderPng(macLargeSvg, 256, 256, join(root, 'clients/desktop/src-tauri/icons/128x128@2x.png'));
const png512 = renderPng(macLargeSvg, 512, 512, join(root, 'clients/desktop/src-tauri/icons/icon.png'));
const png1024 = execFileSync('rsvg-convert', ['-w', '1024', '-h', '1024', '-f', 'png'], {
  input: macLargeSvg,
  maxBuffer: 32 * 1024 * 1024,
});

writeIcns(
  [
    { type: 'ic11', data: png32 },
    { type: 'ic12', data: png64 },
    { type: 'ic07', data: png128 },
    { type: 'ic13', data: png256 },
    { type: 'ic08', data: png256 },
    { type: 'ic14', data: png512 },
    { type: 'ic09', data: png512 },
    { type: 'ic10', data: png1024 },
  ],
  join(root, 'clients/desktop/src-tauri/icons/icon.icns'),
);

renderPng(
  terminalMailMark({ ...brandDarkPalette, mode: 'raycast', scale: 0.88, idPrefix: 'ray' }),
  512,
  512,
  join(root, 'clients/raycast/assets/extension-icon.png'),
);

const pwaRoundedSvg = terminalMailMark({ ...brandDarkPalette, mode: 'pwa', scale: 0.96, idPrefix: 'pwa' });
const pwaMaskableSvg = terminalMailMark({ ...brandDarkPalette, mode: 'full', scale: 0.78, idPrefix: 'pwa-mask' });
renderPng(pwaRoundedSvg, 192, 192, join(root, 'clients/web/public/pwa-192.png'));
renderPng(pwaRoundedSvg, 512, 512, join(root, 'clients/web/public/pwa-512.png'));
renderPng(pwaMaskableSvg, 512, 512, join(root, 'clients/web/public/pwa-maskable-512.png'));

writeFileSync(join(root, 'clients/web/public/favicon.svg'), faviconSvg);
writeFileSync(join(root, 'site/public/favicon.svg'), faviconSvg);

renderPng(
  terminalMailMark({ ...brandDarkPalette, mode: 'full', scale: 1.0, idPrefix: 'apple-touch' }),
  180,
  180,
  join(root, 'site/public/apple-touch-icon.png'),
);

console.log('Generated unified mxr brand icons across iOS, macOS, Raycast, web, and site.');
