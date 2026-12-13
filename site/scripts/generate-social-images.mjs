import sharp from 'sharp';
import { fileURLToPath } from 'node:url';

const envelope = await sharp(fileURLToPath(new URL('../public/programmable-mail.svg', import.meta.url)), { density: 144 })
  .resize({ width: 600 })
  .png()
  .toBuffer();

const og = `
<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="630" viewBox="0 0 1200 630">
  <rect width="1200" height="630" fill="#071522"/>
  <path d="m82 62 19 19-19 19-19-19Z" fill="none" stroke="#57d5ff" stroke-width="4"/>
  <circle cx="82" cy="81" r="4" fill="#ffd166"/>
  <text x="117" y="92" fill="#f4f9fc" font-family="monospace" font-size="32" font-weight="700">mxr.sh</text>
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
<svg xmlns="http://www.w3.org/2000/svg" width="180" height="180" viewBox="0 0 180 180">
  <rect width="180" height="180" rx="36" fill="#071522"/>
  <path d="M90 28 152 90 90 152 28 90Z" fill="none" stroke="#57d5ff" stroke-width="9"/>
  <circle cx="90" cy="90" r="12" fill="#ffd166"/>
  <path d="M57 90H77M103 90H123" stroke="#f4f9fc" stroke-width="8" stroke-linecap="round"/>
</svg>`;

await Promise.all([
  sharp(Buffer.from(og)).composite([{ input: envelope, left: 600, top: 62 }]).png().toFile(fileURLToPath(new URL('../public/og.png', import.meta.url))),
  sharp(Buffer.from(icon)).png().toFile(fileURLToPath(new URL('../public/apple-touch-icon.png', import.meta.url))),
]);

console.log('Wrote site/public/og.png and site/public/apple-touch-icon.png');
