import sharp from 'sharp';
import { fileURLToPath } from 'node:url';

const envelope = await sharp(fileURLToPath(new URL('../public/programmable-mail.svg', import.meta.url)), { density: 144 })
  .resize({ width: 600 })
  .png()
  .toBuffer();

const og = `
<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="630" viewBox="0 0 1200 630">
  <defs>
    <clipPath id="og-pkt"><rect x="64" y="61" width="46" height="36" rx="7"/></clipPath>
  </defs>
  <rect width="1200" height="630" fill="#071522"/>
  <rect x="64" y="61" width="46" height="36" rx="7" fill="#13263a"/>
  <g clip-path="url(#og-pkt)">
    <path d="M64 62.5 L87 78 L110 62.5" fill="none" stroke="#4f719c" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/>
  </g>
  <rect x="64" y="61" width="46" height="36" rx="7" fill="none" stroke="#435e82" stroke-width="2.4"/>
  <path d="M73 74 L82.5 81 L73 88" fill="none" stroke="#57d5ff" stroke-width="4.6" stroke-linecap="round" stroke-linejoin="round"/>
  <rect x="87" y="84" width="14" height="4.4" rx="2.2" fill="#f4f9fc"/>
  <circle cx="87" cy="78" r="2.6" fill="#ffd166"/>
  <text x="124" y="91" fill="#f4f9fc" font-family="monospace" font-size="32" font-weight="700">mxr.sh</text>
  <g font-family="sans-serif">
    <g font-size="74" font-weight="800" letter-spacing="-3">
      <text x="60" y="227" fill="#fff9e9">Make your email</text>
      <text x="60" y="310" fill="#57d5ff" font-style="italic">programmable.</text>
    </g>
    <g font-size="28" fill="#c7d8e5">
      <text x="64" y="390">Search offline with the CLI or build</text>
      <text x="64" y="429">on the local API for your mail.</text>
    </g>
  </g>
  <rect x="64" y="489" width="582" height="74" rx="10" fill="#0d2234" stroke="#294963" stroke-width="2"/>
  <text x="84" y="534" fill="#f4f9fc" font-family="monospace" font-size="21"><tspan fill="#57d5ff">$</tspan> mxr search <tspan fill="#ffd166">'subject:failed'</tspan> --format json</text>
</svg>`;

const icon = `
<svg xmlns="http://www.w3.org/2000/svg" width="180" height="180" viewBox="0 0 120 120">
  <defs>
    <linearGradient id="at-bg" x1="0" y1="0" x2="0.4" y2="1">
      <stop offset="0%" stop-color="#142133"/>
      <stop offset="100%" stop-color="#070d16"/>
    </linearGradient>
    <linearGradient id="at-shell" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#1f2e44"/>
      <stop offset="100%" stop-color="#101927"/>
    </linearGradient>
    <linearGradient id="at-prompt" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="#6ce0ff"/>
      <stop offset="100%" stop-color="#2885f5"/>
    </linearGradient>
    <clipPath id="at-pkt"><rect x="16" y="25" width="88" height="70" rx="14"/></clipPath>
  </defs>
  <rect width="120" height="120" fill="url(#at-bg)"/>
  <rect x="16" y="25" width="88" height="70" rx="14" fill="url(#at-shell)"/>
  <g clip-path="url(#at-pkt)">
    <path d="M16 27.5 L60 58.5 L104 27.5" fill="none" stroke="#4f719c" stroke-width="3.0" stroke-linecap="round" stroke-linejoin="round"/>
  </g>
  <rect x="16" y="25" width="88" height="70" rx="14" fill="none" stroke="#435e82" stroke-width="2.9"/>
  <path d="M32 50 L49.5 63 L32 76" fill="none" stroke="url(#at-prompt)" stroke-width="8.6" stroke-linecap="round" stroke-linejoin="round"/>
  <rect x="58.5" y="69.5" width="26" height="7.6" rx="3.8" fill="#f4f9fc"/>
  <circle cx="60" cy="58.5" r="4.7" fill="#ffd166"/>
</svg>`;

await Promise.all([
  sharp(Buffer.from(og)).composite([{ input: envelope, left: 600, top: 62 }]).png().toFile(fileURLToPath(new URL('../public/og.png', import.meta.url))),
  sharp(Buffer.from(icon)).png().toFile(fileURLToPath(new URL('../public/apple-touch-icon.png', import.meta.url))),
]);

console.log('Wrote site/public/og.png and site/public/apple-touch-icon.png');
