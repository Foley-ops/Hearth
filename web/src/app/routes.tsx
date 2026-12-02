import { Navigate, type RouteObject } from 'react-router';
import { GuardianShell } from './GuardianShell';
import { SetupPage } from '../features/auth/SetupPage';
import { LoginPage } from '../features/auth/LoginPage';
import { SettingsPage } from '../features/settings/SettingsPage';
import { WeekPage } from '../features/week/WeekPage';
import { GradebookPage } from '../features/gradebook/GradebookPage';
import { AssessmentsPage } from '../features/assessments/AssessmentsPage';
import { CommunityPage } from '../features/community/CommunityPage';
import { ConductPage } from '../features/community/Conduct';
import { TranscriptPage } from '../features/portfolio/TranscriptPage';
import { AssessmentReportPage } from '../features/assessments/Checks';
import { LessonsPage } from '../features/lessons/LessonsPage';
import { BooksPage } from '../features/books/BooksPage';
import { StructurePage } from '../features/books/StructurePage';
import { BuilderPage } from '../features/builder/BuilderPage';
import { AssignmentDetail } from '../features/student/AssignmentDetail';
import { CompliancePage } from '../features/compliance/CompliancePage';
import { LibraryPage } from '../features/library/LibraryPage';
import { PluginsPage } from '../features/plugins/PluginsPage';
import { PluginPage } from '../features/plugins/ui/PluginSlot';
import { ProgressPage } from '../features/progress/ProgressPage';
import { PortfolioPage } from '../features/portfolio/PortfolioPage';
import { ReviewPage } from '../features/review/ReviewPage';
import { TodayPage } from '../features/today/TodayPage';
import { StudentBooks } from '../features/student/StudentBooks';
import { StudentGrades, StudentPortfolio } from '../features/student/StudentGrades';
import { MyWork } from '../features/student/MyWork';
import { StudentAssessment } from '../features/student/StudentAssessment';
import { StudentShell } from '../features/student/StudentShell';
import { StudentToday } from '../features/student/StudentToday';
import { Placeholder } from './Placeholder';
import { StudentProgress } from '../features/student/StudentProgress';
import { AboutMe } from '../features/student/AboutMe';

/** Every route in PROJECT §B6. Screens replace their placeholder as they are built. */
export const routes: RouteObject[] = [
  { path: '/', element: <Navigate to="/today" replace /> },
  { path: '/setup', element: <SetupPage /> },
  { path: '/signup', element: <SetupPage signup /> },
  { path: '/login', element: <LoginPage /> },
  {
    element: <GuardianShell />,
    children: [
      { path: '/today', element: <TodayPage /> },
      { path: '/week', element: <WeekPage /> },
      { path: '/lessons', element: <LessonsPage /> },
      { path: '/gradebook', element: <GradebookPage /> },
      { path: '/progress', element: <ProgressPage /> },
      { path: '/assessments', element: <AssessmentsPage /> },
      { path: '/assessments/attempts/:attemptId', element: <AssessmentReportPage /> },
      { path: '/books', element: <BooksPage /> },
      { path: '/books/textbooks/:id/builder', element: <BuilderPage /> },
      { path: '/books/textbooks/:id/structure', element: <StructurePage /> },
      { path: '/compliance', element: <CompliancePage /> },
      { path: '/library', element: <LibraryPage /> },
      { path: '/review/:submissionId', element: <ReviewPage /> },
      { path: '/portfolio/:studentId', element: <PortfolioPage /> },
      { path: '/transcript/:studentId', element: <TranscriptPage /> },
      { path: '/settings/*', element: <SettingsPage /> },
      { path: '/community/conduct', element: <ConductPage /> },
      { path: '/community/*', element: <CommunityPage /> },
      { path: '/plugins', element: <PluginsPage /> },
      { path: '/plugins/view/:pluginId/:view', element: <PluginPage /> },
    ],
  },
  {
    path: '/student',
    element: <StudentShell />,
    children: [
      { index: true, element: <Navigate to="/student/today" replace /> },
      { path: 'today', element: <StudentToday /> },
      { path: 'work', element: <MyWork /> },
      { path: 'work/:assignmentId', element: <AssignmentDetail /> },
      { path: 'assessments/:attemptId', element: <StudentAssessment /> },
      { path: 'books', element: <StudentBooks /> },
      { path: 'grades', element: <StudentGrades /> },
      { path: 'portfolio', element: <StudentPortfolio /> },
      { path: 'progress', element: <StudentProgress /> },
      { path: 'me', element: <AboutMe /> },
    ],
  },
  { path: '*', element: <Placeholder title="Page not found" /> },
];
