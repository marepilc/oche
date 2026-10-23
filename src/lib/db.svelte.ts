import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { uuid7, type GameRecord } from './core/record';
import type { DrillSettings } from './core/drills';
import type { Player, X01Settings } from './core/x01';

/** Outside Tauri (plain `vite dev` in a browser) nothing is stored. */
export const hasBackend = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export interface GameSummary {
  id: string;
  mode: GameRecord['mode'];
  settings: X01Settings | DrillSettings;
  startedAt: string;
  finishedAt: string | null;
  winnerId: string | null;
  legs: number;
  players: { id: string; name: string; legsWon: number; scored: number; darts: number; turns: number }[];
}

export interface RemoteConfig {
  enabled: boolean;
  kind: 'postgres' | 'mysql';
  host: string;
  port: number;
  database: string;
  user: string;
  ssl: 'disable' | 'prefer' | 'require';
}

export type RemoteContents =
  | { kind: 'empty' }
  | { kind: 'oche'; version: number; latest: number }
  | { kind: 'foreign'; tables: string[] };

export type SyncStatus =
  | { state: 'off' }
  | { state: 'synced' }
  | { state: 'pushing'; pending: number }
  | { state: 'error'; pending: number; message: string };

export const players = () => (hasBackend ? invoke<Player[]>('players_list') : Promise.resolve([]));

/** The stored player with this name, created when there is none. */
export const playerNamed = (name: string): Promise<Player> =>
  hasBackend ? invoke<Player>('player_named', { name }) : Promise.resolve({ id: uuid7(), name });

export const saveGame = (game: GameRecord) => (hasBackend ? invoke<void>('game_save', { game }) : Promise.resolve());
export const deleteGame = (id: string) => (hasBackend ? invoke<void>('game_delete', { id }) : Promise.resolve());
export const loadGame = (id: string) => invoke<{ game: GameRecord; players: Player[] }>('game_load', { id });
export const games = (limit = 100) =>
  hasBackend ? invoke<GameSummary[]>('games_list', { limit }) : Promise.resolve([] as GameSummary[]);

export interface PlayerStats {
  games: number;
  legsPlayed: number;
  legsWon: number;
  bestLeg: number | null;
  darts: number;
  scored: number;
  first9Darts: number;
  first9Scored: number;
  n180: number;
  n140: number;
  n100: number;
  checkouts: number;
  checkoutChances: number;
  bestCheckout: number;
  highestVisit: number;
  /** X01 visits scoring 0–59, 60–99, 100–139, 140–179 and 180. */
  visits: [number, number, number, number, number];
  /** Segments that finished legs (25 for the bull), most used first. */
  finishes: { segment: number; count: number }[];
  timeline: { gameId: string; startedAt: string; average: number; first9: number }[];
  heat: { segment: number; ring: string; count: number }[];
  cricket: { games: number; legsPlayed: number; legsWon: number; darts: number; marks: number };
  atc: { games: number; legsPlayed: number; legsWon: number; darts: number; bestLeg: number | null };
  /** Marks per round, game by game. */
  cricketTimeline: GameValue[];
  /** Darts per won leg, game by game. */
  atcTimeline: GameValue[];
  training: GameSummary[];
}

export interface GameValue {
  gameId: string;
  startedAt: string;
  value: number;
}

/**
 * A game variant a player has played: `x01-501-do`, `x01-301-di-do`, `x01-501-so`, `cricket`, `cricket-ct`,
 * `atc`, `atc-skips`, or a drill kind (`checkout`, `scoring`, `bobs27`).
 */
export interface Variant {
  key: string;
  mode: GameRecord['mode'];
  games: number;
  lastPlayed: string;
}

/**
 * Statistics of one player, from games started at or after `since` (ISO time; all games when null),
 * of one variant or of all of them.
 */
export const playerStats = (id: string, since: string | null = null, variant: string | null = null) =>
  invoke<PlayerStats>('player_stats', { id, since, variant });

/** The variants a player has played since `since`, most played first. */
export const playerVariants = (id: string, since: string | null = null) => invoke<Variant[]>('player_variants', { id, since });

export const remoteGet = () => invoke<{ config: RemoteConfig; hasPassword: boolean }>('remote_get');
export const remoteTest = (config: RemoteConfig, password: string) =>
  invoke<RemoteContents>('remote_test', { config, password });
export const remoteConnect = (config: RemoteConfig, password: string) =>
  invoke<RemoteContents>('remote_connect', { config, password });
export const remoteDisconnect = () => invoke<void>('remote_disconnect');
export const remoteImport = () => invoke<{ players: number; games: number }>('remote_import');
export const syncNow = () => (hasBackend ? invoke<void>('sync_now') : Promise.resolve());

export const sync = $state<{ status: SyncStatus }>({ status: { state: 'off' } });

/** Keeps `sync.status` current. Returns a cleanup function. */
export function followSync(): () => void {
  if (!hasBackend) return () => {};
  invoke<SyncStatus>('sync_status').then((s) => {
    sync.status = s;
  });
  const off = listen<SyncStatus>('sync-status', (e) => {
    sync.status = e.payload;
  });
  return () => void off.then((f) => f());
}

/**
 * Saves `record()` whenever it changes. Call from a component; the effect lives as long as it does.
 * Games without a confirmed turn are not stored.
 */
export function autosave(record: () => GameRecord, onerror: (e: unknown) => void) {
  let last = '';
  // Saves run one after another, so an undo right after a confirm cannot be overtaken.
  let queue = Promise.resolve();
  $effect(() => {
    const r = record();
    const json = r.legs.length ? JSON.stringify(r) : '';
    if (json === last) return;
    // Undoing every turn takes the game out of the history again.
    const save = json ? () => saveGame(r) : () => deleteGame(r.id);
    last = json;
    queue = queue.then(save).catch(onerror);
  });
}
