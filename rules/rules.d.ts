export interface Candidate {
  id: string; provider: string; model: string; kind: string;
  cache_affinity: number; quota_remaining: number; failure_rate: number;
  cost_per_1k_micro: number;
}
export interface RoutingContext {
  workspace_id: string; model: string; session_hash: string;
  candidates: Candidate[];
}
export interface RoutingDecision {
  prefer_sticky_session?: boolean;
  candidates: { id: string; weight: number }[];
  model?: string;
}
export declare function route(ctx: RoutingContext): RoutingDecision;
