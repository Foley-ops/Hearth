// Response shapes of core commands used by the UI.

export type Role = 'guardian' | 'coteacher' | 'student';

export interface Student {
  id: string;
  householdId: string;
  displayName: string;
  birthdate: string;
  gradeLabel: string | null;
  color: string;
  simplifiedMode: boolean;
  canSeeGrades: boolean;
  canSelfMark: boolean;
  archived: boolean;
  age: number;
  hasPin: boolean;
}

export interface Me {
  user: { id: string; displayName: string; role: Role; studentId: string | null };
  role: Role;
  household: { id: string; name: string; timezone: string };
  student: Omit<Student, 'age' | 'hasPin'> | null;
  csrfToken: string | null;
}

export interface StudentTile {
  id: string;
  displayName: string;
  color: string;
}

export interface AuthStatus {
  setupNeeded: boolean;
  /** A hosted, multi-household Hearth. */
  hosted?: boolean;
  signedIn: boolean;
  me: Me | null;
  studentTiles: StudentTile[];
  householdName: string | null;
  jurisdictions?: { id: string; name: string }[];
}
