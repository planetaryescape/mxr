import sharp from 'sharp';
import { fileURLToPath } from 'node:url';

const og = `
<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="630" viewBox="0 0 1200 630">
  <rect width="1200" height="630" fill="#071522"/>
  <rect x="64" y="56" width="28" height="28" rx="6" fill="#0d2234" stroke="#294963"/>
  <path d="M78 62 L86 70 L78 78 L70 70 Z" fill="#57d5ff"/>
  <circle cx="78" cy="70" r="2.2" fill="#ffd166"/>
  <text x="106" y="77" fill="#57d5ff" font-family="monospace" font-size="22" font-weight="700">mxr.sh</text>
  <text x="220" y="76" fill="#8fa8bc" font-family="monospace" font-size="16" letter-spacing="0.8">PRIVATE LOCAL EMAIL FOR MAC · CLI · TUI · AGENTS</text>
  <path d="M64 104H1136" stroke="#294963"/>

  <text x="64" y="196" fill="#f4f9fc" font-family="sans-serif" font-size="56" font-weight="800" letter-spacing="-2">Your email, fast and</text>
  <text x="64" y="264" fill="#57d5ff" font-family="sans-serif" font-size="56" font-weight="800" font-style="italic" letter-spacing="-2">private on your Mac.</text>
  <text x="64" y="328" fill="#c7d8e5" font-family="sans-serif" font-size="22">One synced local mailbox for Gmail, Outlook,</text>
  <text x="64" y="360" fill="#c7d8e5" font-family="sans-serif" font-size="22">iCloud, and IMAP. Shared by your app and agents.</text>

  <rect x="64" y="424" width="234" height="58" rx="8" fill="#57d5ff"/>
  <text x="181" y="460" text-anchor="middle" fill="#071522" font-family="sans-serif" font-size="19" font-weight="700">Download for Mac</text>
  <rect x="312" y="424" width="320" height="58" rx="8" fill="#0d2234" stroke="#294963"/>
  <text x="472" y="459" text-anchor="middle" fill="#f4f9fc" font-family="monospace" font-size="13.5">brew install planetaryescape/mxr/mxr</text>
  <text x="64" y="556" fill="#8fa8bc" font-family="monospace" font-size="14.5">macOS 13+ (Apple silicon &amp; Intel) · Linux · MIT / Apache-2.0</text>

  <rect x="664" y="138" width="472" height="398" rx="10" fill="#0d2234" stroke="#294963"/>
  <path d="M664 184H1136" stroke="#294963"/>
  <circle cx="690" cy="161" r="5" fill="#ffd166"/>
  <circle cx="708" cy="161" r="5" fill="#57d5ff"/>
  <circle cx="726" cy="161" r="5" fill="#587088"/>
  <text x="752" y="166" fill="#8fa8bc" font-family="monospace" font-size="14">mxr · Now · 50,000 synced locally</text>

  <text x="692" y="222" fill="#57d5ff" font-family="monospace" font-size="13" letter-spacing="1">PEOPLE WAITING ON YOU</text>
  <rect x="692" y="236" width="416" height="72" rx="6" fill="#132c42" stroke="#294963"/>
  <text x="710" y="264" fill="#f4f9fc" font-family="sans-serif" font-size="18" font-weight="700">Samir Patel · Contract renewal</text>
  <text x="710" y="290" fill="#c7d8e5" font-family="sans-serif" font-size="15">Your turn since yesterday · PDF attached</text>

  <text x="692" y="344" fill="#ffd166" font-family="monospace" font-size="13" letter-spacing="1">ARCHIVE INSTANT ANSWER</text>
  <rect x="692" y="358" width="416" height="76" rx="6" fill="#071522" stroke="#294963"/>
  <text x="710" y="387" fill="#57d5ff" font-family="monospace" font-size="15">/ lisbon booking ref</text>
  <text x="710" y="416" fill="#f4f9fc" font-family="monospace" font-size="17" font-weight="700">K7QX2M · TAP Air LHR → LIS · 20 Oct</text>

  <path d="M664 492H1136" stroke="#294963"/>
  <circle cx="692" cy="514" r="4" fill="#57d5ff"/>
  <text x="706" y="519" fill="#8fa8bc" font-family="monospace" font-size="14">connected · Mac app · TUI · CLI · MCP</text>
</svg>`;

const icon = `
<svg xmlns="http://www.w3.org/2000/svg" width="180" height="180" viewBox="0 0 180 180">
  <rect width="180" height="180" rx="36" fill="#071522"/>
  <path d="M90 28 152 90 90 152 28 90Z" fill="none" stroke="#57d5ff" stroke-width="9"/>
  <circle cx="90" cy="90" r="12" fill="#ffd166"/>
  <path d="M57 90H77M103 90H123" stroke="#f4f9fc" stroke-width="8" stroke-linecap="round"/>
</svg>`;

await Promise.all([
  sharp(Buffer.from(og)).png().toFile(fileURLToPath(new URL('../public/og.png', import.meta.url))),
  sharp(Buffer.from(icon)).png().toFile(fileURLToPath(new URL('../public/apple-touch-icon.png', import.meta.url))),
]);

console.log('Wrote site/public/og.png and site/public/apple-touch-icon.png');
