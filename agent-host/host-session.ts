// implements: fake-hosts/contract
import type { OrchestratorProfile, WorkerProfile } from './bootstrap.js';
import type { Decision, DecisionKind } from './frame.js';

export type Failure = { surface: string; code: string; details: unknown };
export type Observation =
  | { type: 'sdk'; kind: string; native: Record<string, string>; payload: unknown; failures: Failure[] }
  | { type: 'decision_requested'; request_id: string; tool_use_id?: string; kind: DecisionKind; payload: unknown }
  | { type: 'decision_settled'; request_id: string; epoch: number; outcome: 'answered' | 'cancelled' }
  | { type: 'process_exited'; exit_code: number | null; signal: string | null }
  | ({ type: 'host_state' } & HostState);
/** How far the native process got: launched, its stream ended, it exited, or it never started. */
export type NativeState = 'unstarted' | 'running' | 'stream_ended' | 'exited' | 'spawn_failed';
/** The host's own account of its session: whether a turn runs, the inputs it was handed and still
 * holds, the last inputs it was handed at all, the decisions it waits on, and whether the provider
 * said it is idle. */
export type HostState = {
  turn_open: boolean;
  native: NativeState;
  outstanding_inputs: string[];
  offered_inputs: string[];
  open_decisions: string[];
  idle: boolean;
};
export const UNSTARTED: HostState = { turn_open: false, native: 'unstarted', outstanding_inputs: [], offered_inputs: [], open_decisions: [], idle: false };
/** How many of the inputs a host was handed it names in its state. */
export const MAX_OFFERED = 64;
/** Reports the session's state each time it differs from the last one reported. */
export class StateReport {
  private last?: string;
  constructor(private observe: (observation: Observation) => number | void, private read: () => HostState) {}
  changed(): void {
    const state = this.read();
    const key = JSON.stringify(state);
    if (key === this.last) return;
    this.last = key;
    try { this.observe({ type: 'host_state', ...state }); } catch { /* The host records its own storage failure. */ }
  }
}
/** Keeps the last `MAX_OFFERED` inputs handed to a session, oldest first. */
export function remember(offered: string[], input: string): void {
  offered.push(input);
  if (offered.length > MAX_OFFERED) offered.splice(0, offered.length - MAX_OFFERED);
}
export type DecisionRequest = { request_id: string; epoch: number; kind: DecisionKind; tool_use_id: string | null; asked: Record<string, unknown> };
export type HostConfiguration = {
  executable: string;
  cwd: string;
  env: Readonly<Record<string, string | undefined>>;
  observe: (observation: Observation) => number | void;
  beforeSpawn?: () => void;
  nativeRpcError?: (method: string, code: string, message: string) => void;
  sessionId?: string;
  resume?: boolean;
  stateDirectory?: string;
  processGeneration?: string;
  accountId?: string;
  hostRelease?: string;
  orchestrator?: OrchestratorProfile;
  worker?: WorkerProfile;
  /** How long the native session may take to open before its input is refused as never offered. */
  openingTimeoutMs?: number;
};
/** Positive adapter proof that this input was never submitted to the native model. */
export class InputNotOffered extends Error {
  constructor(readonly code: string) { super(code); }
}
/** Positive adapter proof that a native control made no state change. */
export class ControlNotApplied extends Error {
  constructor(readonly code: string) { super(code); }
}
export interface HostSession {
  readonly finished: Promise<void>;
  /** Set when the native session ended without being asked to: nothing it runs can go on. */
  readonly failure?: string;
  /** The session's own state, for a host that reports it. */
  state?(): HostState;
  offer(inputId: string, prompt: string): void | Promise<void>;
  respond(request: DecisionRequest, decision: Decision): boolean;
  interrupt(): Promise<unknown>;
  interruptTurn(): Promise<void>;
  forceStop(): Promise<void>;
  close(): void;
  supportedModels(): Promise<ReadonlyArray<{ value: string }>>;
  setModel(model: string): Promise<void>;
  setPermissionMode(mode: 'default' | 'plan' | 'dontAsk'): Promise<void>;
  mcpServerStatus(): Promise<ReadonlyArray<{ name?: unknown; status?: unknown; error?: unknown; source?: unknown; config?: { type?: unknown; command?: unknown; url?: unknown } }>>;
  reconnectMcpServer(server: string): Promise<void>;
  mcpAuthenticate(server: string): Promise<unknown>;
  mcpClearAuth(server: string): Promise<unknown>;
}
export type SessionFactory = (configuration: HostConfiguration) => HostSession;
