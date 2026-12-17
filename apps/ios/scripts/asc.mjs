import { createPrivateKey, sign } from 'node:crypto';
import { readFileSync } from 'node:fs';

const keyId = process.env.ASC_KEY_ID;
const issuer = process.env.ASC_ISSUER_ID;
const keyPath = process.env.ASC_KEY_PATH;
if (!keyId || !issuer || !keyPath) {
  throw new Error('Set ASC_KEY_ID, ASC_ISSUER_ID and ASC_KEY_PATH');
}

export function token() {
  const b64 = (value) => Buffer.from(JSON.stringify(value)).toString('base64url');
  const now = Math.floor(Date.now() / 1000);
  const input = `${b64({ alg: 'ES256', kid: keyId, typ: 'JWT' })}.${b64({
    iss: issuer,
    iat: now,
    exp: now + 1200,
    aud: 'appstoreconnect-v1',
  })}`;
  const signature = sign('sha256', Buffer.from(input), {
    key: createPrivateKey(readFileSync(keyPath)),
    dsaEncoding: 'ieee-p1363',
  });
  return `${input}.${signature.toString('base64url')}`;
}

export async function asc(method, path, body) {
  const response = await fetch(`https://api.appstoreconnect.apple.com${path}`, {
    method,
    headers: {
      authorization: `Bearer ${token()}`,
      'content-type': 'application/json',
    },
    body: body === undefined ? undefined : typeof body === 'string' ? body : JSON.stringify(body),
  });
  const text = await response.text();
  return { status: response.status, json: text ? JSON.parse(text) : null };
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const [method = 'GET', path = '/v1/apps', body] = process.argv.slice(2);
  const result = await asc(method, path, body);
  console.log(result.status, JSON.stringify(result.json, null, 2));
}
