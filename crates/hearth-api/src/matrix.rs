//! Authorization matrix: every registered command, run as guardian, co-teacher, the student
//! who owns the data ("own" = Eli) and a sibling (June), with the expected allow/deny.
//! "Deny" means `Forbidden`; any other result (including validation errors) counts as allowed.
//! A command registered without a row fails `every_command_has_a_row`.

use hearth_core::CoreError;
use serde_json::Value;

use crate::testkit::Kit;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum E {
    A,
    D,
}
use E::{A, D};

/// (command, payload with $ELI/$JUNE placeholders, [guardian, coteacher, own student, sibling]).
pub type Row = (&'static str, &'static str, [E; 4]);

pub const ROWS: &[Row] = &[
    // auth
    ("auth.status", "{}", [A, A, A, A]),
    ("auth.setupGuardian", "{}", [A, A, A, A]),
    ("auth.login", "{}", [A, A, A, A]),
    ("auth.loginStudentPin", "{}", [A, A, A, A]),
    ("auth.logout", "{}", [A, A, A, A]),
    ("auth.signup", "{}", [D, D, D, D]),
    ("household.signinCode", "{}", [A, D, D, D]),
    ("auth.me", "{}", [A, A, A, A]),
    // household + students
    ("household.get", "{}", [A, A, A, A]),
    ("household.update", r#"{"name":"Home"}"#, [A, D, D, D]),
    ("student.list", "{}", [A, A, A, A]),
    ("student.create", r#"{"displayName":"Ada","birthdate":"2018-01-02"}"#, [A, D, D, D]),
    ("student.update", r#"{"id":"$ELI","gradeLabel":"5th"}"#, [A, D, D, D]),
    ("student.setPin", r#"{"id":"$ELI","pin":"1234"}"#, [A, D, D, D]),
    ("student.archive", r#"{"id":"$ELI","archived":false}"#, [A, D, D, D]),
    // categories
    ("category.list", "{}", [A, A, A, A]),
    (
        "category.create",
        r##"{"label":"Music","kind":"enrichment","colorBg":"#FFFFFF","colorFg":"#000000"}"##,
        [A, D, D, D],
    ),
    ("category.update", r#"{"id":"x"}"#, [A, D, D, D]),
    // schedule
    ("schedule.listRange", r#"{"from":"2026-11-09T00:00:00Z","to":"2026-11-14T00:00:00Z"}"#, [A, A, A, A]),
    ("schedule.createBlock", "{}", [A, D, D, D]),
    ("schedule.updateBlock", r#"{"id":"$ELI_BLOCK","title":"Maths"}"#, [A, D, D, D]),
    (
        "schedule.moveOccurrence",
        r#"{"blockId":"$ELI_BLOCK","occurrenceStart":"2026-11-10T15:00:00Z","newStart":"2026-11-11T15:00:00Z"}"#,
        [A, D, D, D],
    ),
    (
        "schedule.setStatus",
        r#"{"blockId":"$ELI_BLOCK","occurrenceStart":"2026-11-10T15:00:00Z","status":"done"}"#,
        [A, A, A, D],
    ),
    // Voice logging (S348): something already done, logged as a done one-off block.
    ("schedule.logDone", "{}", [A, D, D, D]),
    ("schedule.deleteBlock", r#"{"id":"$ELI_BLOCK"}"#, [A, D, D, D]),
    ("schedule.shiftForward", r#"{"studentId":"$ELI","fromDate":"2026-11-10"}"#, [A, D, D, D]),
    ("schedule.conflicts", r#"{"from":"2026-11-09T00:00:00Z","to":"2026-11-14T00:00:00Z"}"#, [A, A, D, D]),
    ("schedule.totals", r#"{"from":"2026-11-09T00:00:00Z","to":"2026-11-14T00:00:00Z"}"#, [A, A, D, D]),
    ("schedule.unscheduled", "{}", [A, D, D, D]),
    ("rhythm.list", "{}", [A, D, D, D]),
    ("rhythm.create", r#"{"name":"Day","blocks":[]}"#, [A, D, D, D]),
    ("rhythm.update", r#"{"id":"x","name":"Day","blocks":[]}"#, [A, D, D, D]),
    ("rhythm.apply", r#"{"rhythmId":"x","dates":[]}"#, [A, D, D, D]),
    // courses, lessons, assignments, grades
    ("course.list", "{}", [A, A, A, A]),
    ("course.get", r#"{"id":"$COURSE"}"#, [A, D, D, D]),
    ("course.create", r#"{"title":"Art","gradingScheme":"complete"}"#, [A, D, D, D]),
    ("course.update", r#"{"id":"$COURSE","title":"Math 5","gradingScheme":"points"}"#, [A, D, D, D]),
    ("course.enroll", r#"{"id":"$COURSE","studentIds":["$ELI"]}"#, [A, D, D, D]),
    ("subject.list", "{}", [A, A, D, D]),
    ("subject.create", r#"{"name":"Math"}"#, [A, D, D, D]),
    ("subject.update", r#"{"id":"x","name":"Math"}"#, [A, D, D, D]),
    ("unit.list", r#"{"courseId":"$COURSE"}"#, [A, A, D, D]),
    ("unit.create", r#"{"courseId":"$COURSE","title":"U2"}"#, [A, D, D, D]),
    ("lesson.list", r#"{"studentId":"$ELI"}"#, [A, A, A, D]),
    ("lesson.create", r#"{"unitId":"$UNIT","title":"4.2"}"#, [A, D, D, D]),
    ("lesson.update", r#"{"id":"$ELI_LESSON","title":"4.1b"}"#, [A, D, D, D]),
    ("lesson.setStatus", r#"{"id":"$ELI_LESSON","status":"in_progress"}"#, [A, A, D, D]),
    ("lesson.board", r#"{"studentId":"$ELI"}"#, [A, A, A, D]),
    ("assignment.list", r#"{"studentId":"$ELI"}"#, [A, A, A, D]),
    ("assignment.get", r#"{"id":"$ELI_ASSIGNMENT"}"#, [A, A, A, D]),
    ("assignment.create", "{}", [A, D, D, D]),
    ("assignment.update", r#"{"id":"$ELI_ASSIGNMENT"}"#, [A, D, D, D]),
    ("assignment.delete", r#"{"id":"$ELI_ASSIGNMENT"}"#, [A, D, D, D]),
    // Rubrics (S330): adults read them; only guardians save or attach.
    ("rubric.list", "{}", [A, A, D, D]),
    (
        "rubric.save",
        r#"{"title":"Essay","criteria":[{"label":"Ideas","levels":[{"label":"Strong","points":2,"descriptor":"Clear"},{"label":"Weak","points":1,"descriptor":"Unclear"}]}],"assignmentId":"$ELI_ASSIGNMENT"}"#,
        [A, D, D, D],
    ),
    ("rubric.attach", r#"{"assignmentId":"$ELI_ASSIGNMENT","rubricId":null}"#, [A, D, D, D]),
    ("grade.set", r#"{"assignmentId":"$ELI_ASSIGNMENT","score":5}"#, [A, A, D, D]),
    ("grade.reportCard", r#"{"studentId":"$ELI"}"#, [A, A, D, D]),
    ("attendance.summary", r#"{"studentId":"$ELI"}"#, [A, A, D, D]),
    ("gradebook.course", r#"{"courseId":"$COURSE","studentId":"$ELI"}"#, [A, A, A, D]),
    // books, reading, textbooks, structure
    ("book.lookupIsbn", r#"{"isbn":"9781934124215"}"#, [A, A, D, D]),
    ("book.create", r#"{"title":"Heidi","kind":"reading"}"#, [A, A, A, A]),
    ("book.update", r#"{"id":"$BOOK","title":"Treasure Island","kind":"reading"}"#, [A, D, D, D]),
    ("book.list", "{}", [A, A, A, A]),
    ("reading.list", r#"{"studentId":"$ELI"}"#, [A, A, A, D]),
    ("portfolio.list", r#"{"studentId":"$ELI"}"#, [A, A, A, D]),
    ("portfolio.star", r#"{"studentId":"$ELI","sourceType":"submission","sourceId":"$ELI_SUBMISSION"}"#, [A, A, D, D]),
    ("portfolio.unstar", r#"{"id":"missing"}"#, [A, A, D, D]),
    ("portfolio.nudges", "{}", [A, A, D, D]),
    ("portfolio.buildPdf", r#"{"studentId":"$ELI"}"#, [A, A, D, D]),
    ("reading.stats", r#"{"studentId":"$ELI"}"#, [A, A, A, D]),
    ("reading.start", r#"{"studentId":"$ELI","bookId":"$BOOK","startedOn":"2026-11-10"}"#, [A, A, A, D]),
    ("reading.logSession", r#"{"entryId":"$ELI_READING","onDate":"2026-11-10","minutes":20}"#, [A, A, A, D]),
    ("reading.finish", r#"{"id":"$ELI_READING","on":"2026-11-10"}"#, [A, A, A, D]),
    ("reading.abandon", r#"{"id":"$ELI_READING","on":"2026-11-10"}"#, [A, A, D, D]),
    ("reading.setHarder", r#"{"id":"$ELI_READING","harder":true}"#, [A, A, D, D]),
    ("reading.addCheck", r#"{"entryId":"$ELI_READING","kind":"narration_text"}"#, [A, A, D, D]),
    ("reading.checks", r#"{"entryId":"$ELI_READING"}"#, [A, A, A, D]),
    ("reading.submitCheck", r#"{"id":"x"}"#, [A, A, A, A]),
    ("reading.submitCheck", r#"{"id":"$ELI_CHECK"}"#, [A, A, A, D]),
    ("reading.markChecked", r#"{"id":"x"}"#, [A, A, D, D]),
    ("textbook.list", "{}", [A, A, A, A]),
    ("textbook.list", r#"{"studentId":"$ELI"}"#, [A, A, A, D]),
    ("textbook.add", "{}", [A, D, D, D]),
    ("textbook.update", r#"{"id":"$ELI_TEXTBOOK","paceUnitsPerWeek":5}"#, [A, D, D, D]),
    ("textbook.setStatus", r#"{"id":"$ELI_TEXTBOOK","status":"in_use"}"#, [A, D, D, D]),
    ("textbook.projection", r#"{"textbookId":"$ELI_TEXTBOOK"}"#, [A, A, A, D]),
    ("structure.get", r#"{"textbookId":"$ELI_TEXTBOOK"}"#, [A, A, A, D]),
    ("structure.quickEntry", r#"{"textbookId":"$ELI_TEXTBOOK","chapters":1}"#, [A, D, D, D]),
    ("structure.upsertNode", r#"{"textbookId":"$ELI_TEXTBOOK","kind":"chapter"}"#, [A, D, D, D]),
    ("structure.deleteNode", r#"{"id":"$ELI_NODE"}"#, [A, D, D, D]),
    ("structure.setStatus", r#"{"id":"$ELI_NODE","status":"done"}"#, [A, A, D, D]),
    ("structure.importPack", r#"{"textbookId":"$ELI_TEXTBOOK","pack":{}}"#, [A, D, D, D]),
    ("structure.exportPack", r#"{"textbookId":"$ELI_TEXTBOOK"}"#, [A, D, D, D]),
    // assignment builder
    ("template.list", "{}", [A, A, D, D]),
    (
        "assignment.generatePreview",
        r#"{"textbookId":"$ELI_TEXTBOOK","nodeIds":["$ELI_NODE"],"templateKey":"aops-section"}"#,
        [A, D, D, D],
    ),
    (
        "assignment.generateCommit",
        r#"{"textbookId":"$ELI_TEXTBOOK","nodeIds":["$ELI_NODE"],"templateKey":"aops-section","days":["MO"]}"#,
        [A, D, D, D],
    ),
    // answer keys: guardians only, never students
    ("answerKey.list", r#"{"textbookId":"$ELI_TEXTBOOK"}"#, [A, D, D, D]),
    (
        "answerKey.set",
        r#"{"textbookId":"$ELI_TEXTBOOK","entries":[{"problemLabel":"1.1.1","answer":"7","requireLowestTerms":false}]}"#,
        [A, D, D, D],
    ),
    // student work, attachments, comments
    ("submission.getOrCreateDraft", r#"{"assignmentId":"$ELI_ASSIGNMENT"}"#, [A, A, A, D]),
    ("submission.saveDraft", r#"{"id":"$ELI_SUBMISSION","textBody":"hi"}"#, [A, A, A, D]),
    ("work.heartbeat", r#"{"assignmentId":"$ELI_ASSIGNMENT"}"#, [A, A, A, D]),
    ("submission.submit", r#"{"id":"$ELI_SUBMISSION"}"#, [A, A, A, D]),
    ("submission.list", "{}", [A, A, A, A]),
    ("submission.list", r#"{"studentId":"$ELI"}"#, [A, A, A, A]),
    ("submission.get", r#"{"id":"$ELI_SUBMISSION"}"#, [A, A, A, D]),
    ("submission.return", r#"{"id":"$ELI_SUBMISSION","feedback":"Show work"}"#, [A, A, D, D]),
    ("submission.markFixed", r#"{"id":"$ELI_SUBMISSION","itemIds":[]}"#, [A, A, A, D]),
    // answers read from photos (an accepted AI draft, S335): guardians only
    ("submission.recordAnswers", r#"{"submissionId":"$ELI_SUBMISSION","answers":[]}"#, [A, D, D, D]),
    ("attachment.list", r#"{"ownerType":"submission","ownerId":"$ELI_SUBMISSION"}"#, [A, A, A, D]),
    ("attachment.delete", r#"{"id":"missing"}"#, [A, A, A, A]),
    ("attachment.delete", r#"{"id":"$ELI_ATTACHMENT"}"#, [A, A, A, D]),
    (
        "attachment.upload",
        r#"{"ownerType":"submission","ownerId":"$ELI_SUBMISSION","name":"a.png","mime":"image/png","dataBase64":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="}"#,
        [A, A, A, D],
    ),
    // the high-school record's files (COLLEGE_PREP §3.3): guardians add and remove, adults list
    ("attachment.list", r#"{"ownerType":"transcript_entry","ownerId":"$ELI_LINE"}"#, [A, A, D, D]),
    ("attachment.list", r#"{"ownerType":"course","ownerId":"$COURSE"}"#, [A, A, D, D]),
    ("attachment.delete", r#"{"id":"$ELI_LINE_FILE"}"#, [A, D, D, D]),
    (
        "attachment.upload",
        r#"{"ownerType":"transcript_entry","ownerId":"$ELI_LINE","name":"a.png","mime":"image/png","dataBase64":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="}"#,
        [A, D, D, D],
    ),
    (
        "attachment.upload",
        r#"{"ownerType":"course","ownerId":"$COURSE","name":"a.png","mime":"image/png","dataBase64":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="}"#,
        [A, D, D, D],
    ),
    ("comment.list", r#"{"targetType":"submission","targetId":"$ELI_SUBMISSION"}"#, [A, A, A, D]),
    ("comment.add", r#"{"targetType":"submission","targetId":"$ELI_SUBMISSION","body":"Nice"}"#, [A, A, A, D]),
    // compliance and program windows: guardian only
    ("compliance.status", "{}", [A, D, D, D]),
    ("compliance.tasks", "{}", [A, D, D, D]),
    ("compliance.completeTask", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("compliance.coverage", "{}", [A, D, D, D]),
    ("compliance.generateDocument", r#"{"requirementKey":"tx-withdrawal-letter"}"#, [A, D, D, D]),
    ("program.windows", "{}", [A, D, D, D]),
    ("program.syncNow", "{}", [A, D, D, D]),
    ("program.follow", r#"{"windowId":"missing"}"#, [A, D, D, D]),
    ("program.unfollow", r#"{"windowId":"missing"}"#, [A, D, D, D]),
    ("today.summary", "{}", [A, A, D, D]),
    ("note.create", r#"{"studentId":"$ELI","body":"Built a bird feeder"}"#, [A, A, D, D]),
    ("note.list", r#"{"studentId":"$ELI"}"#, [A, A, D, D]),
    // external assessment results
    (
        "result.create",
        r#"{"studentId":"$ELI","testName":"MAP Growth","takenOn":"2026-05-01","scaleScore":214}"#,
        [A, A, D, D],
    ),
    ("result.list", r#"{"studentId":"$ELI"}"#, [A, A, D, D]),
    ("result.delete", r#"{"id":"missing"}"#, [A, D, D, D]),
    // assessments
    ("assessment.list", "{}", [A, A, D, D]),
    ("assessment.assign", r#"{"assessmentId":"missing","studentId":"$ELI"}"#, [A, A, D, D]),
    ("assessment.attempts", "{}", [A, A, A, A]),
    ("assessment.current", r#"{"attemptId":"$ELI_ATTEMPT"}"#, [A, A, A, D]),
    ("assessment.respond", r#"{"attemptId":"$ELI_ATTEMPT","itemId":"s1-q1","response":{"choice":1}}"#, [A, A, A, D]),
    ("assessment.score", r#"{"attemptId":"$ELI_ATTEMPT","itemId":"s2-q3","points":1}"#, [A, A, D, D]),
    ("assessment.report", r#"{"attemptId":"$ELI_ATTEMPT"}"#, [A, A, D, D]),
    // transcript
    ("transcript.list", r#"{"studentId":"$ELI"}"#, [A, A, D, D]),
    ("transcript.upsert", r#"{"studentId":"$ELI","schoolYear":"2026–27","title":"Prealgebra"}"#, [A, D, D, D]),
    ("transcript.delete", r#"{"id":"missing"}"#, [A, D, D, D]),
    (
        "transcript.setMeta",
        r#"{"studentId":"$ELI","gpa":"3.71","gpaScale":"unweighted, 4.0 scale","gradingScale":"A 90–100"}"#,
        [A, D, D, D],
    ),
    ("transcript.fill", r#"{"studentId":"$ELI"}"#, [A, D, D, D]),
    ("transcript.pdf", r#"{"studentId":"$ELI"}"#, [A, A, D, D]),
    ("transcript.descriptionsPdf", r#"{"studentId":"$ELI"}"#, [A, A, D, D]),
    ("transcript.export", r#"{"studentId":"$ELI"}"#, [A, A, D, D]),
    // calendar feeds
    ("calendar.icsUrl", r#"{"scope":"household"}"#, [A, D, D, D]),
    ("calendar.rotateIcsToken", r#"{"scope":"student","studentId":"$ELI"}"#, [A, D, D, D]),
    ("calendar.providers", "{}", [A, D, D, D]),
    ("calendar.connect", r#"{"provider":"google"}"#, [A, D, D, D]),
    ("calendar.remoteCalendars", r#"{"provider":"caldav"}"#, [A, D, D, D]),
    ("calendar.links", "{}", [A, D, D, D]),
    ("calendar.addLink", r#"{"provider":"caldav","calendarId":"https://x/cal/","studentId":"$ELI"}"#, [A, D, D, D]),
    ("calendar.removeLink", r#"{"id":"$A_CAL_LINK"}"#, [A, D, D, D]),
    ("calendar.disconnect", r#"{"provider":"caldav"}"#, [A, D, D, D]),
    ("calendar.sync", "{}", [A, D, D, D]),
    ("calendar.adoptEvent", r#"{"externalEventId":"$A_CAL_EVENT","categoryId":"x"}"#, [A, D, D, D]),
    // community (guardian only; students never reach it)
    ("community.status", "{}", [A, D, D, D]),
    ("community.signIn", r#"{"username":"ana","password":"pw"}"#, [A, D, D, D]),
    ("community.signOut", "{}", [A, D, D, D]),
    ("community.rooms", "{}", [A, D, D, D]),
    ("community.messages", r#"{"roomId":"!coop:hearth.test"}"#, [A, D, D, D]),
    ("community.send", r#"{"roomId":"!coop:hearth.test","body":"hi"}"#, [A, D, D, D]),
    ("community.createGroup", r#"{"name":"Math circle"}"#, [A, D, D, D]),
    ("community.startDirect", r#"{"userId":"@bo:hearth.test"}"#, [A, D, D, D]),
    (
        "community.shareEvent",
        r#"{"roomId":"!coop:hearth.test","title":"Park","start":"2026-11-20T10:00:00-06:00","end":"2026-11-20T11:00:00-06:00"}"#,
        [A, D, D, D],
    ),
    (
        "community.addEvent",
        r#"{"title":"Park","start":"2026-11-20T10:00:00-06:00","end":"2026-11-20T11:00:00-06:00"}"#,
        [A, D, D, D],
    ),
    ("community.sharePack", r#"{"roomId":"!coop:hearth.test","packId":"missing"}"#, [A, D, D, D]),
    ("community.shareLesson", r#"{"roomId":"!coop:hearth.test","lessonId":"$ELI_LESSON"}"#, [A, D, D, D]),
    ("community.report", r#"{"roomId":"!coop:hearth.test","eventId":"$e1"}"#, [A, D, D, D]),
    ("community.block", r#"{"userId":"@troll:hearth.test"}"#, [A, D, D, D]),
    ("community.blocked", "{}", [A, D, D, D]),
    ("community.myLevel", r#"{"roomId":"!coop:hearth.test"}"#, [A, D, D, D]),
    (
        "community.setModerator",
        r#"{"roomId":"!coop:hearth.test","userId":"@bo:hearth.test","moderator":true}"#,
        [A, D, D, D],
    ),
    ("community.removeMember", r#"{"roomId":"!coop:hearth.test","userId":"@bo:hearth.test"}"#, [A, D, D, D]),
    ("community.takeDown", r#"{"roomId":"!coop:hearth.test","eventId":"$e1"}"#, [A, D, D, D]),
    // privacy
    ("privacy.consents", "{}", [A, D, D, D]),
    ("privacy.deleteHousehold", r#"{"confirm":"not the name"}"#, [A, D, D, D]),
    // content packs
    // progress analytics: guardians; the student view for the student it belongs to
    ("progress.summary", r#"{"studentId":"$ELI","range":"term"}"#, [A, D, D, D]),
    ("progress.metric", r#"{"studentId":"$ELI","metricKey":"A2"}"#, [A, D, D, D]),
    ("progress.balance", r#"{"studentId":"$ELI"}"#, [A, D, D, D]),
    // College targets (S376, COLLEGE_PREP §7.1): guardians only.
    ("college.list", r#"{"studentId":"$ELI"}"#, [A, D, D, D]),
    (
        "college.save",
        r#"{"target":{"studentId":"$ELI","name":"Example College","sourceUrl":"https://example.edu/admissions","checkedOn":"2026-11-30"},"requirements":[{"kind":"area","area":"english","requiredUnits":4}]}"#,
        [A, D, D, D],
    ),
    ("college.delete", r#"{"id":"$ELI_TARGET"}"#, [A, D, D, D]),
    ("college.gaps", r#"{"studentId":"$ELI"}"#, [A, D, D, D]),
    ("college.link", r#"{"requirementId":"$ELI_REQ","transcriptEntryId":"$ELI_LINE"}"#, [A, D, D, D]),
    ("college.unlink", r#"{"requirementId":"$ELI_REQ","transcriptEntryId":"$ELI_LINE"}"#, [A, D, D, D]),
    ("college.courseLinks", "{}", [A, D, D, D]),
    // A child's own goals (S383, COLLEGE_PREP §5, §7.1): each student her own row; adults are
    // refused; the guardian reads them, read-only.
    ("goals.mine", "{}", [D, D, A, A]),
    ("goals.setMine", r#"{"colleges":"Matrix college","afterSchool":"Matrix plan"}"#, [D, D, A, A]),
    ("goals.get", r#"{"studentId":"$ELI"}"#, [A, D, D, D]),
    ("progress.flags", r#"{"studentId":"$ELI"}"#, [A, D, D, D]),
    ("progress.dismissFlag", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("progress.snoozeFlag", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("progress.settings.get", "{}", [A, D, D, D]),
    ("progress.settings.set", r#"{"gapPoints":20}"#, [A, D, D, D]),
    ("progress.studentOptions", r#"{"studentId":"$ELI"}"#, [A, D, D, D]),
    ("progress.setStudentOptions", r#"{"studentId":"$ELI","enabled":false}"#, [A, D, D, D]),
    ("progress.studentView", r#"{"studentId":"$ELI"}"#, [A, A, A, D]),
    // drafts inbox (guardians only)
    // ai.run.*: an unknown run is "not found" for everyone (counted as allowed); owners only see theirs.
    ("ai.run.poll", r#"{"runId":"missing"}"#, [A, A, A, A]),
    ("ai.run.cancel", r#"{"runId":"missing"}"#, [A, A, A, A]),
    // Settings → AI: guardians only.
    ("ai.settings", "{}", [A, D, D, D]),
    ("ai.log", "{}", [A, D, D, D]),
    ("ai.provider.add", r#"{"kind":"openai_compat","label":"x","baseUrl":"not a url"}"#, [A, D, D, D]),
    ("ai.provider.update", r#"{"id":"missing","label":"x","baseUrl":"http://localhost:11434/v1"}"#, [A, D, D, D]),
    ("ai.provider.setKey", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("ai.provider.remove", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("ai.provider.setBudget", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("ai.provider.refreshModels", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("ai.model.probe", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("ai.model.update", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("ai.feature.set", r#"{"key":"rubric","enabled":false}"#, [A, D, D, D]),
    ("ai.student.set", r#"{"studentId":"$ELI","key":"hint_tutor","enabled":false}"#, [A, D, D, D]),
    ("ai.privateTerms.set", r#"{"terms":[]}"#, [A, D, D, D]),
    ("ai.student.setInterests", r#"{"studentId":"$ELI","interests":["horses"]}"#, [A, D, D, D]),
    // Student helpers (S349, ADR-149): students only, own work; the guardian reads conversations,
    // co-teachers never; never MCP. A helper that is off is Unavailable (allowed), so a scope bug
    // still shows in the own-student column.
    ("tutor.status", r#"{"assignmentId":"$ELI_ASSIGNMENT"}"#, [D, D, A, D]),
    (
        "tutor.ask",
        r#"{"assignmentId":"$ELI_ASSIGNMENT","feature":"hint_tutor","itemId":"$ELI_ITEM1","message":"help"}"#,
        [D, D, A, D],
    ),
    ("tutor.end", r#"{"sessionId":"$ELI_TUTOR"}"#, [D, D, A, D]),
    ("tutor.session", r#"{"id":"$ELI_TUTOR"}"#, [A, D, A, D]),
    ("tutor.sessions", r#"{"studentId":"$ELI"}"#, [A, D, D, D]),
    ("tutor.setOff", r#"{"targetType":"assignment","targetId":"$ELI_ASSIGNMENT","off":false}"#, [A, D, D, D]),
    ("tutor.offList", "{}", [A, D, D, D]),
    // The portal's helpers (S352, ADR-152): students only. Off for everyone in the Kit, so a
    // student's own call is Unavailable (allowed) and a sibling's session or work is Forbidden.
    // Eli's quiz answer on a hint session is Invalid; his flag is Unavailable (no helper on).
    ("helper.status", "{}", [D, D, A, A]),
    ("helper.wordHelp", r#"{"word":"fraction","from":"page"}"#, [D, D, A, A]),
    ("helper.quiz.start", r#"{"assignmentId":"$ELI_ASSIGNMENT"}"#, [D, D, A, D]),
    ("helper.quiz.answer", r#"{"sessionId":"$ELI_TUTOR","index":0,"response":"1"}"#, [D, D, A, D]),
    ("helper.flag", r#"{"sessionId":"$ELI_TUTOR","turn":2}"#, [D, D, A, D]),
    ("helper.dictate", r#"{"audioBase64":"AAAA","field":"typed"}"#, [D, D, A, A]),
    // Speech engines on this Hearth (S346): guardians only.
    ("speech.status", "{}", [A, D, D, D]),
    ("speech.configure", r#"{"sttModel":null}"#, [A, D, D, D]),
    ("speech.model.download", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("speech.model.import", r#"{"path":"missing"}"#, [A, D, D, D]),
    ("speech.model.remove", r#"{"file":"missing"}"#, [A, D, D, D]),
    ("speech.voice.import", r#"{"dir":"missing"}"#, [A, D, D, D]),
    ("speech.voice.try", "{}", [A, D, D, D]),
    // Read-aloud (S347): anyone may ask whether it works for them. `speech.speak` picks the feature
    // from the actor: read_aloud (off in the Kit: Unavailable) for adults; for a student, word_help
    // behind the student gate (S352; off in the Kit: Unavailable).
    ("speech.available", "{}", [A, A, A, A]),
    ("speech.speak", r#"{"text":"Hello"}"#, [A, A, A, A]),
    // Accessibility (S355, ADR-155): everyone sets their own; guardians set a student's display;
    // translation and voice typing are for adults (off in the Kit: Unavailable, allowed).
    ("a11y.get", "{}", [A, A, A, A]),
    ("a11y.set", r#"{"display":"easier"}"#, [A, A, A, A]),
    ("a11y.getStudent", r#"{"studentId":"$ELI"}"#, [A, D, D, D]),
    ("a11y.setStudent", r#"{"studentId":"$ELI","display":"easier"}"#, [A, D, D, D]),
    ("a11y.translate", r#"{"language":"es","segments":["Today"]}"#, [A, A, D, D]),
    ("a11y.voiceType", r#"{"audioBase64":"AAAA","field":"comment"}"#, [A, A, D, D]),
    // AI features (S316): adults; each feature's own audience is checked inside (an adult feature
    // here, so the co-teacher row stays allowed once it ships).
    ("ai.features", "{}", [A, A, D, D]),
    ("ai.run", r#"{"feature":"syllabus","input":{"textbookId":"$ELI_TEXTBOOK"}}"#, [A, A, D, D]),
    // The warning under an AI field (ADR-179): adults, who type those requests; reads and stores nothing.
    ("ai.sensitiveCheck", r#"{"text":"He has ADHD"}"#, [A, A, D, D]),
    ("draft.list", "{}", [A, D, D, D]),
    ("draft.get", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("draft.accept", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("draft.discard", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("draft.pdf", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("pack.list", "{}", [A, D, D, D]),
    ("pack.install", r#"{"dataBase64":"bm90IGEgemlw"}"#, [A, D, D, D]),
    ("pack.setEnabled", r#"{"id":"$A_PACK","enabled":false}"#, [A, D, D, D]),
    ("pack.uninstallPreview", r#"{"id":"$A_PACK"}"#, [A, D, D, D]),
    ("pack.uninstall", r#"{"id":"$A_PACK","confirm":true}"#, [A, D, D, D]),
    ("pack.approveUpdate", r#"{"id":"$A_PACK","approved":[]}"#, [A, D, D, D]),
    ("pack.resume", r#"{"id":"$A_PACK"}"#, [A, D, D, D]),
    ("pack.preview", r#"{"dataBase64":"bm90IGEgemlw"}"#, [A, D, D, D]),
    // plugin views: adults only, never students
    ("plugin.slots", r#"{"slot":"today_card"}"#, [A, A, D, D]),
    ("plugin.render", r#"{"pluginId":"missing","slot":"today_card","view":"v"}"#, [A, A, D, D]),
    ("plugin.runAction", r#"{"pluginId":"missing","action":"x"}"#, [A, A, D, D]),
    ("plugin.settings", "{}", [A, D, D, D]),
    ("plugin.setKillSwitch", r#"{"on":false}"#, [A, D, D, D]),
    ("plugin.callLog", "{}", [A, D, D, D]),
    ("plugin.config", r#"{"id":"$A_PACK"}"#, [A, D, D, D]),
    ("plugin.setConfig", r#"{"id":"$A_PACK","values":{}}"#, [A, D, D, D]),
    ("plugin.setAiApps", r#"{"id":"$A_PACK","on":false}"#, [A, D, D, D]),
    ("pack.pause", r#"{"id":"$A_PACK"}"#, [A, D, D, D]),
    // library
    ("library.resources", "{}", [A, A, D, D]),
    ("library.studies", "{}", [A, A, D, D]),
    ("library.linkCheck", "{}", [A, A, D, D]),
    ("library.addToCourse", r#"{"resourceId":"core-resources:khan-academy","courseId":"$COURSE"}"#, [A, D, D, D]),
    // backups
    ("backup.now", "{}", [A, D, D, D]),
    ("backup.list", "{}", [A, D, D, D]),
    ("backup.configure", r#"{"keepDaily":20}"#, [A, D, D, D]),
    ("backup.restorePreview", r#"{"id":"missing"}"#, [A, D, D, D]),
    ("backup.restore", r#"{"id":"missing"}"#, [A, D, D, D]),
    // export and import
    ("export.json", "{}", [A, D, D, D]),
    ("export.csv", "{}", [A, D, D, D]),
    ("import.preview", r#"{"dataBase64":"bm90IGEgemlw"}"#, [A, D, D, D]),
    ("import.apply", r#"{"dataBase64":"bm90IGEgemlw"}"#, [A, D, D, D]),
    // terms
    ("term.list", "{}", [A, D, D, D]),
    ("term.create", r#"{"name":"Fall","startDate":"2026-08-17","endDate":"2026-12-18"}"#, [A, D, D, D]),
    ("term.update", r#"{"id":"x"}"#, [A, D, D, D]),
    ("term.addBreak", r#"{"termId":"x","name":"B","startDate":"2026-11-23","endDate":"2026-11-27"}"#, [A, D, D, D]),
    ("term.removeBreak", r#"{"id":"x"}"#, [A, D, D, D]),
    // MCP (S303): only connected AI apps reach these, so every UI call is refused.
    ("mcp.tool.listStudents", "{}", [D, D, D, D]),
    ("mcp.tool.getSchedule", "{}", [D, D, D, D]),
    ("mcp.tool.getTextbookStructure", "{}", [D, D, D, D]),
    ("mcp.tool.listAssignments", "{}", [D, D, D, D]),
    ("mcp.tool.getGradebook", "{}", [D, D, D, D]),
    ("mcp.tool.getReadingLog", "{}", [D, D, D, D]),
    ("mcp.tool.getProgress", "{}", [D, D, D, D]),
    ("mcp.tool.getCompliance", "{}", [D, D, D, D]),
    ("mcp.tool.searchLibrary", "{}", [D, D, D, D]),
    ("mcp.tool.draftAssignments", "{}", [D, D, D, D]),
    ("mcp.tool.draftScheduleChange", "{}", [D, D, D, D]),
    ("mcp.tool.draftMessage", "{}", [D, D, D, D]),
    ("mcp.tool.draftFeedback", "{}", [D, D, D, D]),
    ("mcp.tool.draftReportComments", "{}", [D, D, D, D]),
    ("mcp.tool.draftPlan", "{}", [D, D, D, D]),
    ("mcp.tool.applyDraft", "{}", [D, D, D, D]),
    ("mcp.resource.studentSummary", "{}", [D, D, D, D]),
    ("mcp.resource.textbookStructure", "{}", [D, D, D, D]),
    ("mcp.resource.progress", "{}", [D, D, D, D]),
    ("mcp.resource.compliance", "{}", [D, D, D, D]),
    // Connected AI apps (S308): guardians only.
    ("mcp.connection.list", "{}", [A, D, D, D]),
    ("mcp.connection.create", r#"{"appName":"x","scope":"read","transport":"http"}"#, [A, D, D, D]),
    ("mcp.connection.revoke", r#"{"id":"missing"}"#, [A, D, D, D]),
];

pub fn fill(k: &Kit, s: &str) -> Value {
    // Household A's own content pack and calendar rows (seeded by the isolation suite, ADR-177).
    let s = s
        .replace("$A_PACK", crate::isolation::A_PACK)
        .replace("$A_CAL_LINK", crate::isolation::A_CAL_LINK)
        .replace("$A_CAL_EVENT", crate::isolation::A_CAL_EVENT);
    let s = s.replace("$ELI_BLOCK", &k.eli_block).replace("$JUNE_BLOCK", &k.june_block);
    let s =
        s.replace("$ELI_TUTOR", &k.eli_tutor).replace("$JUNE_TUTOR", &k.june_tutor).replace("$ELI_ITEM1", &k.eli_item1);
    let s = s
        .replace("$COURSE", &k.course)
        .replace("$UNIT", &k.unit)
        .replace("$ELI_LESSON", &k.eli_lesson)
        .replace("$ELI_ASSIGNMENT", &k.eli_assignment)
        .replace("$ELI_TEXTBOOK", &k.eli_textbook)
        .replace("$ELI_NODE", &k.eli_node)
        .replace("$ELI_READING", &k.eli_reading)
        .replace("$BOOK", &k.book)
        .replace("$ELI_SUBMISSION", &k.eli_submission)
        .replace("$ELI_ATTACHMENT", &k.eli_attachment)
        .replace("$ELI_CHECK", &k.eli_check)
        .replace("$ELI_ATTEMPT", &k.eli_attempt);
    // `$ELI_LINE_FILE` before `$ELI_LINE`, and all of these before `$ELI`.
    let s = s.replace("$ELI_LINE_FILE", &k.eli_line_file).replace("$ELI_LINE", &k.eli_line);
    let s = s.replace("$ELI_TARGET", &k.eli_target).replace("$ELI_REQ", &k.eli_req);
    serde_json::from_str(&s.replace("$ELI", &k.eli).replace("$JUNE", &k.june)).expect("matrix payload json")
}

async fn outcome(k: &Kit, who: usize, cmd: &str, payload: Value) -> E {
    let actor = match who {
        0 => k.guardian.clone(),
        1 => k.coteacher.clone(),
        2 => k.student_actor(&k.eli),
        _ => k.student_actor(&k.june),
    };
    match k.as_actor(&actor, cmd, payload).await {
        Err(CoreError::Forbidden(_)) => D,
        _ => A,
    }
}

/// Runs every row; returns mismatches as readable strings.
pub async fn run(rows: &[Row]) -> Vec<String> {
    let mut bad = Vec::new();
    for (cmd, payload, expect) in rows {
        let k = Kit::new().await;
        // Least-privileged first so earlier calls cannot change what later ones see.
        for who in [3usize, 2, 1, 0] {
            let got = outcome(&k, who, cmd, fill(&k, payload)).await;
            if got != expect[who] {
                let name = ["guardian", "coteacher", "own student", "sibling"][who];
                bad.push(format!("{cmd} as {name}: expected {:?}, got {got:?}", expect[who]));
            }
        }
    }
    bad
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_a_row() {
        let missing: Vec<_> =
            crate::registry().names().into_iter().filter(|n| !ROWS.iter().any(|(c, _, _)| c == n)).collect();
        assert!(missing.is_empty(), "commands missing from the authorization matrix: {missing:?}");
        let unknown: Vec<_> = ROWS.iter().map(|(c, _, _)| *c).filter(|c| crate::registry().get(c).is_none()).collect();
        assert!(unknown.is_empty(), "matrix rows for unknown commands: {unknown:?}");
    }

    #[tokio::test]
    async fn matrix_holds() {
        let bad = run(ROWS).await;
        assert!(bad.is_empty(), "authorization matrix mismatches:\n{}", bad.join("\n"));
    }

    /// Allowed calls without a student filter must still never return a sibling's records.
    #[tokio::test]
    async fn unfiltered_lists_never_leak_a_sibling() {
        let k = Kit::new().await;
        let june = k.student_actor(&k.june);
        let eli_ids = [
            &k.eli,
            &k.eli_block,
            &k.eli_assignment,
            &k.eli_textbook,
            &k.eli_reading,
            &k.eli_submission,
            &k.eli_attachment,
            &k.eli_lesson,
            &k.eli_attempt,
        ];
        let calls = [
            ("student.list", "{}"),
            ("schedule.listRange", r#"{"from":"2026-11-09T00:00:00Z","to":"2026-11-14T00:00:00Z"}"#),
            ("textbook.list", "{}"),
            ("submission.list", "{}"),
            ("submission.list", r#"{"studentId":"$ELI"}"#),
            ("course.list", "{}"),
            ("auth.me", "{}"),
            ("assessment.attempts", "{}"),
            ("assessment.attempts", r#"{"studentId":"$ELI"}"#),
            ("goals.mine", "{}"),
        ];
        for (cmd, payload) in calls {
            let out = k.as_actor(&june, cmd, fill(&k, payload)).await.unwrap().to_string();
            for id in eli_ids {
                assert!(!out.contains(id.as_str()), "{cmd} as June leaked Eli's {id}: {out}");
            }
        }
        // And Eli still sees his own.
        let eli = k.student_actor(&k.eli);
        let mine = k.as_actor(&eli, "textbook.list", serde_json::json!({})).await.unwrap().to_string();
        assert!(mine.contains(k.eli_textbook.as_str()));
        // Goals (S383): `goals.mine` as June never shows Eli's text, before or after she saves hers.
        let goal_text = [crate::testkit::ELI_GOAL_COLLEGES, crate::testkit::ELI_GOAL_AFTER_SCHOOL];
        let hers = k.as_actor(&june, "goals.mine", serde_json::json!({})).await.unwrap();
        assert_eq!(hers, serde_json::json!({ "goal": null }), "June hasn't written any");
        k.as_actor(&june, "goals.setMine", serde_json::json!({ "colleges": "", "afterSchool": "Be a vet" }))
            .await
            .unwrap();
        let hers = k.as_actor(&june, "goals.mine", serde_json::json!({})).await.unwrap();
        assert_eq!(hers["goal"]["afterSchool"], "Be a vet");
        for out in
            [hers.to_string(), k.as_actor(&june, "goals.setMine", serde_json::json!({})).await.unwrap().to_string()]
        {
            assert!(goal_text.iter().all(|t| !out.contains(t)), "goals as June leaked Eli's text: {out}");
            assert!(!out.contains(k.eli.as_str()), "goals as June leaked Eli's id: {out}");
        }
        // Eli's own text is there for him (so the check above isn't empty).
        let his = k.as_actor(&eli, "goals.mine", serde_json::json!({})).await.unwrap().to_string();
        assert!(goal_text.iter().all(|t| his.contains(t)), "{his}");
    }

    #[tokio::test]
    async fn detects_a_wrong_expectation() {
        let wrong: &[Row] = &[("household.update", r#"{"name":"X"}"#, [A, A, A, A])];
        assert_eq!(run(wrong).await.len(), 3);
    }
}
