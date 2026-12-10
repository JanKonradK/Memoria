/** A QR code carries connection details, never a saved device credential. */
export interface PairingCode {
  kind: 'memoria-pair';
  version: 2;
  addresses: string[];
  code: string;
  fingerprint: string;
}

/**
 * Home-network ranges, plus 100.64.0.0/10 so a private network app such as
 * Tailscale can carry sync when the phone is away from home Wi-Fi.
 */
function syncableAddress(first: number, second: number): boolean {
  return (
    first === 10 ||
    (first === 192 && second === 168) ||
    (first === 172 && second >= 16 && second <= 31) ||
    (first === 100 && second >= 64 && second <= 127)
  );
}

export const DEFAULT_LAN_PORT = 17820;

export function normalizeLanHost(value: string): string {
  const match = /^(?:https?:\/\/)?(\d{1,3}(?:\.\d{1,3}){3})(?::(\d{1,5}))?\/?$/i.exec(value.trim());
  const address = match?.[1];
  if (!address) {
    throw new Error('Check the PC address. Copy it from Memoria on your computer.');
  }
  const parts = address.split('.');
  const octets = parts.map(Number);
  const [first = -1, second = -1] = octets;
  const port = Number(match?.[2] ?? DEFAULT_LAN_PORT);
  const privateIp = parts.length === 4 && octets.every((octet) => octet <= 255) && syncableAddress(first, second);
  if (!privateIp || port < 1 || port > 65535 || parts.some((part) => part.length > 1 && part.startsWith('0'))) {
    throw new Error('Use the PC address shown in Memoria on your computer.');
  }
  return `http://${octets.join('.')}:${port}`;
}

/** Displays a LAN address cleanly for people: strips `http://` and the default port. */
export function formatLanHost(value: string): string {
  const stripped = value
    .trim()
    .replace(/^https?:\/\//i, '')
    .replace(/\/+$/, '');
  return stripped.endsWith(`:${DEFAULT_LAN_PORT}`)
    ? stripped.slice(0, -(String(DEFAULT_LAN_PORT).length + 1))
    : stripped;
}

/** A short 8-character check code derived from a PC's 64-character key fingerprint. */
export function shortFingerprint(fingerprint: string): string {
  const clean = fingerprint.trim().toLowerCase();
  if (!/^[a-f0-9]{8,}$/.test(clean)) return '';
  return `${clean.slice(0, 4)} ${clean.slice(4, 8)}`.toUpperCase();
}

export function parsePairingCode(text: string): PairingCode {
  const invalid = () => new Error('This is not a Memoria connection code. Scan the code in Memoria on your PC.');
  if (text.length > 2048) throw invalid();
  let value: Partial<PairingCode>;
  try {
    value = JSON.parse(text);
  } catch {
    throw invalid();
  }
  if (
    !value ||
    value.kind !== 'memoria-pair' ||
    value.version !== 2 ||
    typeof value.fingerprint !== 'string' ||
    !/^[a-f0-9]{64}$/.test(value.fingerprint) ||
    typeof value.code !== 'string' ||
    !/^\d{8}$/.test(value.code) ||
    !Array.isArray(value.addresses) ||
    value.addresses.length === 0 ||
    value.addresses.length > 8 ||
    value.addresses.some((host) => typeof host !== 'string')
  )
    throw invalid();
  let addresses: string[];
  try {
    addresses = [...new Set(value.addresses.map(normalizeLanHost))];
  } catch {
    throw invalid();
  }
  return { kind: 'memoria-pair', version: 2, addresses, code: value.code, fingerprint: value.fingerprint };
}

export function encodePairingCode(addresses: string[], code: string, fingerprint: string): string {
  const value = { kind: 'memoria-pair', version: 2, addresses: addresses.slice(0, 8), code, fingerprint };
  return JSON.stringify(parsePairingCode(JSON.stringify(value)));
}
