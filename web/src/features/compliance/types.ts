export interface Task {
  id: string;
  requirementId: string;
  studentId: string | null;
  dueOn: string | null;
  status: 'open' | 'done' | 'not_applicable';
  evidenceJson: string;
  completedAt: string | null;
}

export interface Requirement {
  key: string;
  title: string;
  body: string;
  level: 'required' | 'optional' | 'recommended';
  kind: 'one_time' | 'annual' | 'periodic' | 'continuous';
  sources: string[];
  lastVerified: string | null;
  state: 'done' | 'open' | 'ongoing' | 'window';
  tasks: Task[];
  subjects: string[];
  template: string | null;
  windowFeed: string | null;
}

export interface ComplianceStatus {
  jurisdiction: {
    id: string;
    name: string;
    packVersion: string;
    lastVerified: string | null;
    verified: boolean;
    summary: string | null;
    sources: string[];
  };
  requirements: Requirement[];
  compliant: boolean;
}

export interface Coverage {
  subjects: {
    subject: string;
    label: string;
    students: { studentId: string; coveredBy: string[]; collegePrep?: string[] }[];
  }[];
  gaps: { subject: string; studentId: string }[];
}

export interface WindowSource {
  url: string;
  name: string;
  kind: string;
  role: string;
  checkedAt: string;
  result: string;
}

export interface ProgramWindow {
  id: string;
  program: string;
  cycle: string;
  status: 'projected' | 'announced' | 'open' | 'closed';
  pill: string;
  headline: string;
  sub: string;
  countdown: string | null;
  official: boolean;
  opensAt: string | null;
  closesAt: string | null;
  timeline: {
    start: string;
    end: string;
    months: { label: string; left: number }[];
    band: { left: number; width: number; official: boolean } | null;
    today: number | null;
  };
  reminders: { kind: string; at: string }[];
  link: [string, string] | null;
  sources: WindowSource[];
  history: { date: string; change: string }[];
  feedVersion: string;
  lastCheckedAt: string;
  following: boolean;
}

export interface FeedStatus {
  enabled: boolean;
  disabledReason: string | null;
  version: string | null;
  lastCheckedAt: string | null;
  lastSuccessAt: string | null;
  lastError: string | null;
  signatureVerified: boolean;
}

export interface Windows {
  jurisdiction: string;
  windows: ProgramWindow[];
  feed: FeedStatus;
}

export interface Document {
  requirementKey: string;
  title: string;
  markdown: string;
  note: string;
}
