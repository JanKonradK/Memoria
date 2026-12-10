import { assertSyncProtocol, MAX_SYNC_BYTES } from '@memoria/shared';
import type * as LanCrypto from '@memoria/shared/lan-crypto';
import type { LanPacket } from '@memoria/shared/lan-crypto';
import { Capacitor, CapacitorHttp, registerPlugin } from '@capacitor/core';
import {
  emptyState,
  mergeState,
  normalizeLanHost,
  normalizeState,
  parsePairingCode,
  safeParseAppState,
  type AppState,
} from '@memoria/shared';
import { create } from 'zustand';
import { useApp } from './store';
export { normalizeLanHost } from '@memoria/shared';

/**
 * The key exchange and cipher load with the first pairing or sync, not with the
 * first screen. Once loaded, `lan ?? await lanCrypto()` goes on without waiting.
 */
let lan: typeof LanCrypto | undefined;
const lanCrypto = async () => (lan ??= await import('@memoria/shared/lan-crypto'));

const PAIR_KEY = 'memoria-wifi-device';
/** Set from pairing until the first sync has been cleared to run. Survives a restart. */
const FIRST_SYNC_KEY = 'memoria-wifi-first-sync';
const CHOOSE = 'Choose in Settings how this device joins your PC.';
/**
 * `hosts` lists every address the PC has reported, the last working one first.
 * `relay` is the owner's internet relay, as the PC last reported it.
 */
type Pair = {
  host: string;
  hosts: string[];
  secret: string;
  fingerprint: string;
  deviceId: string;
  relay?: string;
};

/** The Android Keystore seals the private key; WebView storage only ever holds the sealed text. */
const DeviceKey = registerPlugin<{
  seal(options: { value: string }): Promise<{ sealed: string }>;
  unseal(options: { sealed: string }): Promise<{ value: string }>;
}>('DeviceKey');

let persisting = Promise.resolve();
/** Writes the pairing with its key sealed. Refuses to store plaintext secrets if the Keystore fails. */
function persistPair(next: Pair) {
  // The public key is derived from the secret on load, so it is not stored.
  const { secret, host, hosts, fingerprint, deviceId, relay } = next;
  const rest = { host, hosts, fingerprint, deviceId, ...(relay ? { relay } : {}) };
  persisting = persisting
    .catch(() => undefined)
    .then(async () => {
      try {
        const stored = { ...rest, sealedSecret: (await DeviceKey.seal({ value: secret })).sealed };
        // A pairing replaced or forgotten meanwhile must not be written back.
        if (pair?.secret === secret) {
          localStorage.setItem(PAIR_KEY, JSON.stringify(stored));
          useLanSync.setState({ keyStorageWarning: '' });
        }
      } catch {
        if (pair?.secret === secret) {
          localStorage.removeItem(PAIR_KEY);
          useLanSync.setState({
            keyStorageWarning:
              'Android Keystore could not lock your sync key, so pairing was not saved to this device. Check your screen lock settings and pair again.',
          });
        }
      }
    });
  return persisting;
}
const MAX_HOSTS = 8;
type LanStatus = 'off' | 'pairing' | 'syncing' | 'choosing' | 'ok' | 'offline' | 'error';
/** Both sides hold games the other has never seen, so combining them is the owner's call. */
export type FirstSyncChoice = { deviceGames: number; pcGames: number };
/** A device paired with the same PC, as the PC last reported it. */
export type LanPeer = { id: string; name: string; lastSeenAt: number | null };
export const useLanSync = create<{
  status: LanStatus;
  host: string;
  error: string;
  keyStorageWarning: string;
  lastSyncAt: number | null;
  choice: FirstSyncChoice | null;
  /** This device's id on the PC, to pick it out of `peers`. */
  deviceId: string;
  pcName: string;
  peers: LanPeer[];
  /** How the last sync reached the PC: its own network, or the internet relay. */
  route: 'wifi' | 'relay' | null;
}>(() => ({
  status: 'off',
  host: '',
  error: '',
  keyStorageWarning: '',
  lastSyncAt: null,
  choice: null,
  deviceId: '',
  pcName: '',
  peers: [],
  route: null,
}));

/** What the PC lists this device as, so the phone and the tablet are told apart. */
export function lanDeviceName(): string {
  const tablet = Math.min(window.screen.width, window.screen.height) >= 600;
  const kind = tablet ? 'Android tablet' : 'Android phone';
  const model = /Android [\d.]+; ([^;)]+?)(?: Build\/[^;)]*)?[;)]/.exec(navigator.userAgent)?.[1]?.trim();
  return model && model !== 'K' && model.length <= 40 ? `${kind} (${model})` : kind;
}

function peersFrom(value: unknown): LanPeer[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((item) => {
    if (!item || typeof item !== 'object') return [];
    const { id, name, lastSeenAt } = item as Record<string, unknown>;
    if (typeof id !== 'string' || typeof name !== 'string') return [];
    return [{ id, name, lastSeenAt: typeof lastSeenAt === 'number' ? lastSeenAt : null }];
  });
}
export const isNativeDevice = () => Capacitor.isNativePlatform();
let pair: Pair | null = null;
let generation = 0;
let inFlight: Promise<void> | null = null;
let pairingInProgress = false;
let dirty = false;
let initialized = false;
let debounce: ReturnType<typeof setTimeout> | undefined;
let lastRevision = 0;
let watchSupported = true;
let watching = false;
let watchRetry: ReturnType<typeof setTimeout> | undefined;
let firstSyncCheck: Promise<void> | null = null;
/** The PC's data as read for the pending choice. Never merged until the owner picks. */
let pcStateForChoice: AppState | null = null;
const firstSyncPending = () => localStorage.getItem(FIRST_SYNC_KEY) !== null;
function clearFirstSync() {
  localStorage.removeItem(FIRST_SYNC_KEY);
  pcStateForChoice = null;
  useLanSync.setState({ choice: null });
}

class LanError extends Error {
  constructor(
    message: string,
    readonly status: number,
  ) {
    super(message);
  }
}

const UNREACHABLE =
  'Cannot reach your PC. Keep Memoria open there, use the same Wi-Fi, and check Device sync in Settings on the PC: Windows may be blocking phones.';
const UNREACHABLE_ANYWHERE =
  'Cannot reach your PC on this network or through your relay. Keep Memoria open on the PC with device sync on.';

/** One plain request to the PC; the exchange below seals and opens what it carries. */
type Transport = {
  send(path: string, data: unknown): Promise<{ status: number; data: Record<string, unknown> | null }>;
  /** Carried by the internet relay, whose own errors arrive as statuses. */
  relayed: boolean;
};

/** Straight to one of the PC's addresses. */
function wifi(host: string, connectTimeout = 8000): Transport {
  return {
    relayed: false,
    send: (path, data) =>
      CapacitorHttp.post({
        url: `${host}${path}`,
        data,
        headers: { 'Content-Type': 'application/json' },
        responseType: 'json',
        connectTimeout,
        readTimeout: path === '/watch' ? 26000 : 15000,
        disableRedirects: true,
      }),
  };
}

/** Through the owner's relay, into the PC's mailbox: the same sealed packets, carried. */
function relayed(relay: string, fingerprint: string): Transport {
  return {
    relayed: true,
    send: async (path, data) => {
      const { relayRoom } = lan ?? (await lanCrypto());
      const response = await CapacitorHttp.post({
        url: `${relay}/v1/rooms/${relayRoom(fingerprint)}/call`,
        data: { path, body: data },
        headers: { 'Content-Type': 'application/json' },
        responseType: 'json',
        connectTimeout: 10000,
        // The relay holds a call up to 25 seconds while the PC answers.
        readTimeout: 35000,
        disableRedirects: true,
      });
      const reply = response.data as { status?: unknown; body?: unknown } | null;
      if (response.status !== 200 || typeof reply?.status !== 'number') throw new Error('Not a Memoria relay.');
      return { status: reply.status, data: (reply.body as Record<string, unknown> | null) ?? null };
    },
  };
}

/** A relay address the PC reported, if it is one this phone may use. */
function relayFrom(value: unknown): string | undefined {
  return typeof value === 'string' && value.length <= 200 && /^https:\/\/[^\s?#]+$/.test(value)
    ? value.replace(/\/+$/, '')
    : undefined;
}

/** A relay or PC refusal carried through the relay; the PC being away counts as offline. */
function relayError(reply: { status: number; data: Record<string, unknown> | null }, fallback: string) {
  const message = typeof reply.data?.error === 'string' ? reply.data.error : fallback;
  return new LanError(message, reply.status === 503 || reply.status === 504 ? 0 : reply.status);
}

function asRecord(value: unknown): Record<string, unknown> | null {
  if (typeof value === 'string') {
    try {
      const parsed = JSON.parse(value) as unknown;
      return parsed && typeof parsed === 'object' ? (parsed as Record<string, unknown>) : null;
    } catch {
      return null;
    }
  }
  return value && typeof value === 'object' ? (value as Record<string, unknown>) : null;
}

async function request(
  transport: Transport,
  path: string,
  data: unknown,
  connection?: Pick<Pair, 'secret'> & { fingerprint?: string },
  onFingerprint?: (fingerprint: string) => void,
): Promise<Record<string, unknown>> {
  if (!isNativeDevice()) throw new Error('Wi-Fi pairing is available in the Android app.');
  if (!connection) throw new Error('Pair this PC again to enable encrypted sync.');
  const { deviceFingerprint, devicePublicKey, lanKeys, sealLan, openLan } = lan ?? (await lanCrypto());
  const unreachable = transport.relayed ? UNREACHABLE_ANYWHERE : UNREACHABLE;
  let response;
  let responseData: Record<string, unknown> | null;
  let packet: LanPacket;
  let responseKey: Uint8Array;
  try {
    const hello = await transport.send('/hello', {});
    const helloData = asRecord(hello.data);
    if (hello.status !== 200) {
      if (transport.relayed) throw relayError({ status: hello.status, data: helloData }, unreachable);
      if (hello.status === 404 || hello.status === 408 || hello.status >= 500) throw new LanError(unreachable, 0);
      throw new LanError(typeof helloData?.error === 'string' ? helloData.error : unreachable, hello.status);
    }
    const pc = helloData?.publicKey;
    if (typeof pc !== 'string' || !/^[a-f0-9]{64}$/.test(pc))
      throw new LanError('The PC key does not match. Scan a new PC code in Settings.', 403);
    const actualFingerprint = deviceFingerprint(pc);
    if (connection.fingerprint && actualFingerprint !== connection.fingerprint)
      throw new LanError('The PC key does not match. Scan a new PC code in Settings.', 403);
    onFingerprint?.(actualFingerprint);
    const phone = devicePublicKey(connection.secret);
    const keys = lanKeys(connection.secret, pc, pc, phone);
    responseKey = keys.response;
    packet = sealLan(keys.request, path, phone, String(helloData?.challenge), data);
    response = await transport.send(path, packet);
    responseData = asRecord(response.data);
  } catch (error) {
    if (error instanceof LanError) throw error;
    throw new LanError(unreachable, 0);
  }
  if (transport.relayed && (response.status === 503 || response.status === 504))
    throw relayError({ status: response.status, data: responseData }, unreachable);
  if (response.status !== 200) {
    if (response.status === 408 || response.status === 502 || response.status === 503 || response.status === 504)
      throw new LanError(typeof responseData?.error === 'string' ? responseData.error : unreachable, 0);
    throw new LanError(
      typeof responseData?.error === 'string'
        ? responseData.error
        : 'Encrypted connection failed. Update both devices and pair again.',
      response.status,
    );
  }
  let body;
  try {
    const reply = responseData as unknown as LanPacket;
    if (reply.challenge !== packet.challenge) throw new Error();
    body = openLan(responseKey, path, reply, packet.nonce);
  } catch {
    throw new LanError('Sync authentication failed. Local edits were kept.', 403);
  }
  if (typeof body.error === 'string') throw new LanError(body.error, Number(body.status) || 500);
  return body;
}

function savePair(next: Pair) {
  pair = next;
  void persistPair(next);
  useLanSync.setState({ host: next.host, deviceId: next.deviceId });
}

/** Valid addresses from a PC reply, the working one first. Unknown entries are dropped. */
function knownHosts(host: string, reported: unknown, previous: string[]): string[] {
  const hosts = [host];
  const add = (value: unknown) => {
    if (typeof value !== 'string') return;
    try {
      hosts.push(normalizeLanHost(value));
    } catch {
      // Ignore an address this build cannot use.
    }
  };
  if (Array.isArray(reported)) reported.forEach(add);
  previous.forEach(add);
  return [...new Set(hosts)].slice(0, MAX_HOSTS);
}

/**
 * The PC on its own network first, then through the owner's internet relay
 * when it is out of reach, so sync works wherever the phone is.
 */
async function requestPc(connection: Pair, path: string, data: unknown): Promise<Record<string, unknown>> {
  const offline = (error: unknown) => error instanceof LanError && error.status === 0;
  const viaRelay = async () => {
    const body = await request(relayed(connection.relay!, connection.fingerprint), path, data, connection);
    useLanSync.setState({ route: 'relay' });
    return body;
  };
  // Away from home last time: one quick look for the PC nearby, then the relay.
  if (connection.relay && useLanSync.getState().route === 'relay') {
    try {
      const body = await request(wifi(connection.host, 1500), path, data, connection);
      useLanSync.setState({ route: 'wifi' });
      return body;
    } catch (error) {
      if (!offline(error)) throw error;
    }
    return viaRelay();
  }
  try {
    const body = await requestNearby(connection, path, data);
    useLanSync.setState({ route: 'wifi' });
    return body;
  } catch (error) {
    if (!connection.relay || !offline(error)) throw error;
    return viaRelay();
  }
}

/**
 * Send to the last working address, then to the PC's other addresses when it
 * cannot be reached, so a new Wi-Fi address or a private network app such as
 * Tailscale keeps sync going without a new code.
 */
async function requestNearby(connection: Pair, path: string, data: unknown): Promise<Record<string, unknown>> {
  const others = connection.hosts.filter((host) => host !== connection.host);
  try {
    return await request(wifi(connection.host, others.length > 0 ? 4000 : 8000), path, data, connection);
  } catch (error) {
    if (!(error instanceof LanError) || error.status !== 0 || others.length === 0) throw error;
    for (const [index, host] of others.entries()) {
      try {
        const body = await request(wifi(host, 4000), path, data, connection);
        if (pair?.secret === connection.secret)
          savePair({ ...connection, host, hosts: knownHosts(host, [], connection.hosts) });
        return body;
      } catch (next) {
        if (!(next instanceof LanError) || next.status !== 0 || index === others.length - 1) throw next;
      }
    }
    throw error;
  }
}

function setStatus(status: LanStatus, error = '') {
  useLanSync.setState({ status, error, ...(status === 'ok' ? { lastSyncAt: Date.now() } : {}) });
  useApp
    .getState()
    .setSyncStatus(
      status === 'ok'
        ? 'ok'
        : status === 'syncing'
          ? 'syncing'
          : status === 'offline' || status === 'error' || status === 'choosing'
            ? 'error'
            : 'idle',
      error,
    );
}

export async function pairLanDevice(hostInput: string, code: string, fingerprint = ''): Promise<void> {
  if (pair) throw new Error('Disconnect this PC before pairing another.');
  const cleanFingerprint = fingerprint.replace(/\s/g, '').toLowerCase();
  return connectToPc([normalizeLanHost(hostInput)], code, cleanFingerprint || undefined);
}

export async function pairLanFromQr(text: string): Promise<void> {
  const payload = parsePairingCode(text);
  return connectToPc(payload.addresses, payload.code, payload.fingerprint);
}

async function connectToPc(hosts: string[], code: string, fingerprint?: string): Promise<void> {
  // Loaded before the checks below, so the in-progress guard is still set without a gap.
  const { newDeviceKey } = lan ?? (await lanCrypto());
  if (pairingInProgress) throw new Error('Already connecting.');
  if (!/^\d{8}$/.test(code.replace(/\s/g, ''))) throw new Error('Enter the eight-digit code from PC Settings.');
  if (fingerprint !== undefined && !/^[a-f0-9]{64}$/.test(fingerprint))
    throw new Error('Enter the PC key fingerprint from PC Settings.');
  const secret = newDeviceKey();
  const credentials = { secret, ...(fingerprint ? { fingerprint } : {}) };
  let resolvedFingerprint = fingerprint ?? '';
  pairingInProgress = true;
  const previous = pair;
  const current = ++generation;
  setStatus('pairing');
  try {
    let host = hosts[0];
    let body: Record<string, unknown> | undefined;
    for (const candidate of hosts) {
      if (current !== generation) return;
      try {
        body = await request(
          wifi(candidate),
          '/pair',
          { code: code.replace(/\s/g, ''), name: lanDeviceName() },
          credentials,
          (actualFingerprint) => {
            resolvedFingerprint = actualFingerprint;
          },
        );
        host = candidate;
        break;
      } catch (error) {
        if (!(error instanceof LanError) || error.status !== 0 || candidate === hosts.at(-1)) throw error;
      }
    }
    if (current !== generation) return;
    if (!body || typeof body.deviceId !== 'string' || !/^[a-f0-9]{64}$/.test(resolvedFingerprint))
      throw new Error('Invalid pairing reply.');
    localStorage.setItem(FIRST_SYNC_KEY, '1');
    pcStateForChoice = null;
    useLanSync.setState({ choice: null, lastSyncAt: null });
    savePair({
      host,
      hosts: knownHosts(host, hosts, []),
      secret,
      fingerprint: resolvedFingerprint,
      deviceId: body.deviceId,
    });
    if (previous) {
      // The PC may have moved to a new Wi-Fi address. Its old credential is
      // still valid there; retire it so reconnecting does not fill device slots.
      const previousHosts = [...new Set([previous.host, host])];
      for (const previousHost of previousHosts)
        void request(wifi(previousHost), '/disconnect', {}, previous).catch(() => undefined);
    }
    await syncLanNow();
  } catch (error) {
    if (current !== generation) return;
    setStatus('error', error instanceof Error ? error.message : String(error));
    throw error;
  } finally {
    pairingInProgress = false;
  }
}

export async function disconnectLanSync(): Promise<void> {
  const previous = pair;
  ++generation;
  pair = null;
  dirty = false;
  lastRevision = 0;
  watchSupported = true;
  clearTimeout(debounce);
  clearTimeout(watchRetry);
  localStorage.removeItem(PAIR_KEY);
  clearFirstSync();
  useLanSync.setState({
    host: '',
    keyStorageWarning: '',
    lastSyncAt: null,
    deviceId: '',
    pcName: '',
    peers: [],
    route: null,
  });
  setStatus('off');
  // Forget locally immediately even when the PC is off. Its Settings can revoke
  // the old device if this best-effort request cannot reach it.
  if (previous) void requestPc(previous, '/disconnect', {}).catch(() => undefined);
}

/**
 * A first sync merges by id, so a device set up on its own would add a second
 * copy of every game the PC already has. Read the PC's data without sending
 * ours, and stop for the owner when each side has games the other has not seen.
 */
function checkFirstSync(): Promise<void> {
  if (firstSyncCheck) return firstSyncCheck;
  const connection = pair;
  const current = generation;
  if (!connection) return Promise.resolve();
  firstSyncCheck = (async () => {
    const live = (state: AppState) => state.games.filter((game) => !game.deleted);
    try {
      const local = live(useApp.getState().state);
      if (local.length > 0) {
        // An empty state changes nothing on the PC; the reply is the PC's own data.
        const response = await requestPc(connection, '/sync', { state: emptyState() });
        if (current !== generation || pair?.secret !== connection.secret) return;
        assertSyncProtocol(response.state);
        if (!safeParseAppState(response.state).success)
          throw new Error('The PC returned invalid data. Update Memoria on both devices. Local edits were kept.');
        const pcState = normalizeState(response.state);
        const known = new Set(pcState.games.map((game) => game.id));
        const pcGames = live(pcState).length;
        const unseen = live(useApp.getState().state).filter((game) => !known.has(game.id)).length;
        if (pcGames > 0 && unseen > 0) {
          pcStateForChoice = pcState;
          useLanSync.setState({ choice: { deviceGames: local.length, pcGames } });
          setStatus('choosing', CHOOSE);
          return;
        }
      }
      clearFirstSync();
    } catch (error) {
      if (current !== generation || pair?.secret !== connection.secret) return;
      if (error instanceof LanError && error.status === 401) {
        localStorage.removeItem(PAIR_KEY);
        clearFirstSync();
        pair = null;
        useLanSync.setState({ host: '' });
      }
      setStatus(
        error instanceof LanError && error.status === 0 ? 'offline' : 'error',
        error instanceof Error ? error.message : String(error),
      );
      return;
    }
    firstSyncCheck = null;
    await syncLanNow();
  })().finally(() => {
    firstSyncCheck = null;
  });
  return firstSyncCheck;
}

/**
 * Answer the first-sync question. `pc` replaces this device's data with the
 * PC's, `combine` keeps every game from both, `cancel` disconnects untouched.
 */
export async function resolveFirstSync(answer: 'pc' | 'combine' | 'cancel'): Promise<void> {
  if (!useLanSync.getState().choice) return;
  if (answer === 'cancel') return disconnectLanSync();
  const pcState = pcStateForChoice;
  if (answer === 'pc') {
    if (!pcState) return;
    useApp.getState().replaceState(pcState);
  }
  clearFirstSync();
  await syncLanNow();
}

export async function syncLanNow(): Promise<void> {
  if (!pair || !isNativeDevice()) return;
  if (firstSyncPending()) {
    // Nothing is sent while the question is open; a failed check is tried again here.
    if (!useLanSync.getState().choice) await checkFirstSync();
    return;
  }
  if (inFlight) {
    dirty = true;
    return inFlight;
  }
  const connection = pair;
  const current = generation;
  const sent = useApp.getState().state;
  if (new TextEncoder().encode(JSON.stringify({ state: sent })).byteLength > MAX_SYNC_BYTES) {
    setStatus('error', 'Data is over the 8 MB sync limit.');
    return;
  }
  let complete!: () => void;
  inFlight = new Promise<void>((resolve) => {
    complete = resolve;
  });
  dirty = false;
  setStatus('syncing');
  let success = false;
  try {
    const response = await requestPc(connection, '/sync', { state: sent });
    const reached = pair;
    if (current !== generation || !reached || reached.secret !== connection.secret) return;
    assertSyncProtocol(response.state);
    const parsed = safeParseAppState(response.state);
    if (!parsed.success)
      throw new Error('The PC returned invalid data. Update Memoria on both devices. Local edits were kept.');
    // Read the store after the response: edits made during the request survive.
    const local = useApp.getState().state;
    dirty ||= local !== sent;
    // Normalize the original clocks: schema repair would turn an impossible
    // future energy reading into "now" and let it replace the current reading.
    useApp.getState().replaceState(mergeState(local, normalizeState(response.state)));
    const hosts = knownHosts(reached.host, response.addresses, reached.hosts);
    // The PC says which relay it answers through, so a phone paired at home keeps syncing away from it.
    // null means the owner removed it; a PC too old to know relays says nothing.
    const relay = 'relay' in response ? relayFrom(response.relay) : reached.relay;
    if (hosts.join() !== reached.hosts.join() || relay !== reached.relay) savePair({ ...reached, hosts, relay });
    useLanSync.setState({
      pcName: typeof response.pc === 'string' ? response.pc : '',
      peers: peersFrom(response.devices),
    });
    if (typeof response.revision === 'number') lastRevision = response.revision;
    setStatus('ok');
    success = true;
    if (initialized && watchSupported && !watching && !document.hidden) void runWatchLoop();
  } catch (error) {
    if (current !== generation || pair?.secret !== connection.secret) return;
    if (error instanceof LanError && error.status === 401) {
      localStorage.removeItem(PAIR_KEY);
      pair = null;
      useLanSync.setState({ host: '' });
    }
    setStatus(
      error instanceof LanError && error.status === 0 ? 'offline' : 'error',
      error instanceof Error ? error.message : String(error),
    );
  } finally {
    inFlight = null;
    complete();
    // Also handles a new pairing while an old, uncancellable native request ends.
    if (pair && (current !== generation || (success && dirty))) {
      clearTimeout(debounce);
      debounce = setTimeout(() => void syncLanNow(), 100);
    }
  }
}

/**
 * Holds one encrypted `/watch` long-poll open against the PC (over Wi-Fi or the
 * internet relay) while this app is in the foreground. The moment the PC or
 * another paired device writes a change, `/watch` returns immediately and
 * triggers `syncLanNow()`. Older PCs without `/watch` return 404, falling back
 * to the 15 s interval timer below.
 */
async function runWatchLoop(): Promise<void> {
  if (watching || !initialized || !isNativeDevice() || !watchSupported) return;
  watching = true;
  let backoffMs = 1500;
  try {
    while (initialized && watchSupported && pair && !document.hidden && !firstSyncPending()) {
      const connection = pair;
      const current = generation;
      try {
        const reply = await requestPc(connection, '/watch', { since: lastRevision, waitMs: 20_000 });
        if (current !== generation || pair?.secret !== connection.secret) break;
        backoffMs = 1500;
        if (typeof reply.revision === 'number') lastRevision = reply.revision;
        if (reply.changed) await syncLanNow();
      } catch (error) {
        if (current !== generation || pair?.secret !== connection.secret) break;
        if (error instanceof LanError && error.status === 404) {
          watchSupported = false;
          break;
        }
        if (error instanceof LanError && error.status === 401) break;
        await new Promise<void>((resolve) => {
          watchRetry = setTimeout(resolve, backoffMs);
        });
        backoffMs = Math.min(backoffMs * 2, 12_000);
      }
    }
  } finally {
    watching = false;
  }
}

export function initLanSync(): void {
  if (initialized || !isNativeDevice()) return;
  initialized = true;
  try {
    const saved = JSON.parse(localStorage.getItem(PAIR_KEY) ?? 'null') as
      (Partial<Pair> & { sealedSecret?: unknown }) | null;
    const restore = (secret: string) => {
      if (!saved || !/^[a-f0-9]{64}$/.test(secret)) return false;
      const host = normalizeLanHost(saved.host ?? '');
      pair = {
        host,
        hosts: knownHosts(host, saved.hosts, []),
        secret,
        fingerprint: saved.fingerprint!,
        deviceId: saved.deviceId!,
        relay: relayFrom(saved.relay),
      };
      useLanSync.setState({ host, deviceId: saved.deviceId! });
      return true;
    };
    const described =
      saved &&
      typeof saved.fingerprint === 'string' &&
      /^[a-f0-9]{64}$/.test(saved.fingerprint) &&
      typeof saved.deviceId === 'string';
    if (described && typeof saved.sealedSecret === 'string') {
      void DeviceKey.unseal({ sealed: saved.sealedSecret }).then(
        ({ value }) => {
          if (!pair && restore(value)) void syncLanNow();
        },
        () => setStatus('error', 'Pair this PC again to enable encrypted sync.'),
      );
    } else if (described && typeof saved.secret === 'string' && restore(saved.secret)) {
      // A key saved in the clear by an older version is sealed now.
      void persistPair(pair!);
    } else if (saved) {
      localStorage.removeItem(PAIR_KEY);
      clearFirstSync();
      setStatus('error', 'Pair this PC again to enable encrypted sync.');
    }
  } catch {
    localStorage.removeItem(PAIR_KEY);
  }
  document.addEventListener('tg-mutated', () => {
    dirty = true;
    clearTimeout(debounce);
    debounce = setTimeout(() => void syncLanNow(), 120);
  });
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) {
      void syncLanNow();
      void runWatchLoop();
    }
  });
  window.addEventListener('online', () => {
    void syncLanNow();
    void runWatchLoop();
  });
  setInterval(() => {
    if (!document.hidden && (!watchSupported || !watching)) void syncLanNow();
  }, 15_000);
  void syncLanNow();
}
