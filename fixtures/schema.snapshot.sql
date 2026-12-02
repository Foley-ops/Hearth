CREATE INDEX ai_cache_by_household ON ai_cache(household_id, created_at);
CREATE INDEX ai_call_log_by_household ON ai_call_log(household_id, at);
CREATE INDEX ai_draft_inbox ON ai_draft(household_id, status, created_at);
CREATE INDEX ai_model_by_provider ON ai_model(provider_id);
CREATE INDEX ai_provider_by_household ON ai_provider(household_id);
CREATE INDEX assessment_attempt_student ON assessment_attempt(student_id, started_at);
CREATE INDEX assignment_event_by_assignment ON assignment_event(assignment_id, kind, at);
CREATE INDEX assignment_event_by_student ON assignment_event(student_id, at);
CREATE INDEX assignment_template_household ON assignment_template(household_id, source_pack_id);
CREATE INDEX audit_log_household ON audit_log(household_id);
CREATE UNIQUE INDEX block_lane_uq ON block_lane(block_id, IFNULL(student_id, ''));
CREATE INDEX block_status_event_by_block ON block_status_event(block_id, at);
CREATE UNIQUE INDEX college_link_course ON college_link(requirement_id, course_id) WHERE course_id IS NOT NULL;
CREATE UNIQUE INDEX college_link_line ON college_link(requirement_id, transcript_entry_id) WHERE transcript_entry_id IS NOT NULL;
CREATE UNIQUE INDEX college_link_result ON college_link(requirement_id, external_result_id) WHERE external_result_id IS NOT NULL;
CREATE INDEX college_target_student ON college_target(student_id, position);
CREATE INDEX consent_household ON consent(household_id, granted_at);
CREATE INDEX course_source_pack ON course(source_pack_id);
CREATE INDEX external_result_student ON external_result(student_id, taken_on);
CREATE UNIQUE INDEX household_signin_code ON household(signin_code);
CREATE INDEX item_attempt_by_student ON item_attempt(student_id, at);
CREATE INDEX mcp_connection_by_household ON mcp_connection(household_id, created_at);
CREATE UNIQUE INDEX mcp_connection_token ON mcp_connection(token_hash);
CREATE INDEX note_student ON note(student_id, on_date);
CREATE INDEX pack_household ON pack(household_id);
CREATE INDEX plugin_call_log_plugin ON plugin_call_log(household_id, plugin_id, at);
CREATE INDEX plugin_definition_household ON plugin_definition(household_id, plugin_id);
CREATE INDEX plugin_definition_plugin ON plugin_definition(plugin_id, kind);
CREATE INDEX plugin_delivery_pending ON plugin_delivery(status, household_id, plugin_id);
CREATE INDEX plugin_event_seq ON plugin_event(household_id, seq);
CREATE INDEX progress_flag_by_student ON progress_flag(household_id, student_id, status);
CREATE INDEX resource_household ON resource(household_id, source_pack_id);
CREATE INDEX resource_source_pack ON resource(source_pack_id);
CREATE INDEX rubric_by_household ON rubric(household_id, title);
CREATE INDEX schedule_block_source_pack ON schedule_block(source_pack_id);
CREATE INDEX structure_event_by_student ON structure_event(student_id, at);
CREATE INDEX study_household ON study(household_id, source_pack_id);
CREATE INDEX study_source_pack ON study(source_pack_id);
CREATE INDEX transcript_entry_student ON transcript_entry(student_id, school_year);
CREATE INDEX tutor_hint_by_problem ON tutor_hint(student_id, assignment_id, problem_label, at);
CREATE INDEX tutor_session_by_student ON tutor_session(student_id, started_at);
CREATE UNIQUE INDEX tutor_session_open ON tutor_session(student_id, COALESCE(assignment_id, ''), feature_key, on_date)
  WHERE ended_at IS NULL;
CREATE TABLE ai_cache (input_hash TEXT NOT NULL, household_id TEXT NOT NULL REFERENCES household(id),
  feature_key TEXT NOT NULL, output_json TEXT NOT NULL, created_at TEXT NOT NULL,
  PRIMARY KEY (household_id, input_hash));
CREATE TABLE ai_call_log (id TEXT PRIMARY KEY, at TEXT NOT NULL, household_id TEXT NOT NULL REFERENCES household(id),
  actor TEXT NOT NULL, feature_key TEXT, mcp_app_id TEXT, data_class TEXT NOT NULL, provider_id TEXT, model TEXT,
  tokens_in INTEGER, tokens_out INTEGER, cost_cents INTEGER, outcome TEXT NOT NULL, cost_microcents INTEGER, provider_label TEXT, provider_local INTEGER, audio_ms INTEGER);
CREATE TABLE ai_draft (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  feature_key TEXT NOT NULL, target_type TEXT, target_id TEXT, payload_json TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('pending','accepted','edited','discarded')),
  provider_id TEXT, model TEXT, prompt_version TEXT, input_hash TEXT, created_at TEXT NOT NULL,
  decided_at TEXT, decided_by TEXT,
  source TEXT NOT NULL DEFAULT 'ai' CHECK (source IN ('plugin','ai')), plugin_id TEXT, mcp_app_id TEXT);
CREATE TABLE ai_feature_setting (feature_key TEXT NOT NULL, household_id TEXT NOT NULL REFERENCES household(id),
  enabled INTEGER NOT NULL DEFAULT 0, model_id TEXT, allow_cloud_class TEXT, monthly_budget_cents INTEGER,
  PRIMARY KEY (feature_key, household_id));
CREATE TABLE ai_model (id TEXT PRIMARY KEY, provider_id TEXT NOT NULL REFERENCES ai_provider(id) ON DELETE CASCADE,
  name TEXT NOT NULL, tier TEXT, caps_json TEXT NOT NULL, probed_at TEXT, price_in_cents_per_mtok INTEGER, price_out_cents_per_mtok INTEGER);
CREATE TABLE ai_provider (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  kind TEXT NOT NULL CHECK (kind IN ('openai_compat','anthropic')),
  label TEXT NOT NULL, base_url TEXT NOT NULL, is_local INTEGER NOT NULL, secret_ref TEXT, created_at TEXT NOT NULL, monthly_budget_cents INTEGER);
CREATE TABLE ai_student_setting (student_id TEXT NOT NULL REFERENCES student(id), feature_key TEXT NOT NULL,
  enabled INTEGER NOT NULL DEFAULT 0, daily_minutes INTEGER, hints_per_problem INTEGER, PRIMARY KEY (student_id, feature_key));
CREATE TABLE answer_key (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  textbook_id TEXT NOT NULL, problem_label TEXT NOT NULL, answer TEXT NOT NULL,
  require_lowest_terms INTEGER NOT NULL DEFAULT 0, UNIQUE (textbook_id, problem_label));
CREATE TABLE app_user (
  id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  role TEXT NOT NULL CHECK (role IN ('guardian','coteacher','student')),
  display_name TEXT NOT NULL, login TEXT UNIQUE, password_hash TEXT, pin_hash TEXT,
  student_id TEXT REFERENCES student(id), created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE assessment (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  pack_id TEXT NOT NULL, version TEXT NOT NULL, title TEXT NOT NULL, subject TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('published','demo','draft')), pack_json TEXT NOT NULL,
  source_pack_id TEXT, installed_at TEXT NOT NULL, detached_from TEXT, UNIQUE (household_id, pack_id));
CREATE TABLE assessment_attempt (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  assessment_id TEXT NOT NULL REFERENCES assessment(id) ON DELETE CASCADE,
  student_id TEXT NOT NULL REFERENCES student(id),
  status TEXT NOT NULL CHECK (status IN ('in_progress','awaiting_scoring','complete')),
  current_section TEXT, path_json TEXT NOT NULL DEFAULT '[]', assigned_by TEXT,
  started_at TEXT NOT NULL, finished_at TEXT, ability_json TEXT);
CREATE TABLE assessment_item (assessment_id TEXT NOT NULL REFERENCES assessment(id) ON DELETE CASCADE,
  section_id TEXT NOT NULL, item_id TEXT NOT NULL, position INTEGER NOT NULL, kind TEXT NOT NULL,
  points INTEGER NOT NULL, skills_json TEXT NOT NULL, PRIMARY KEY (assessment_id, item_id));
CREATE TABLE assessment_response (id TEXT PRIMARY KEY,
  attempt_id TEXT NOT NULL REFERENCES assessment_attempt(id) ON DELETE CASCADE,
  section_id TEXT NOT NULL, item_id TEXT NOT NULL, response_json TEXT NOT NULL, points REAL,
  correct INTEGER, scored_by TEXT, created_at TEXT NOT NULL, scored_at TEXT, UNIQUE (attempt_id, item_id));
CREATE TABLE assignment (id TEXT PRIMARY KEY, course_id TEXT NOT NULL REFERENCES course(id),
  student_id TEXT NOT NULL REFERENCES student(id), lesson_id TEXT REFERENCES lesson(id),
  template_key TEXT, structure_node_id TEXT, title TEXT NOT NULL, steps_json TEXT NOT NULL DEFAULT '[]',
  range_json TEXT, answer_mode TEXT NOT NULL, grading_mode TEXT NOT NULL CHECK (grading_mode IN ('auto','parent','self')),
  category TEXT, points_possible REAL, due_date TEXT,
  status TEXT NOT NULL DEFAULT 'todo' CHECK (status IN ('todo','in_progress','submitted','graded','returned')),
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, rubric_id TEXT REFERENCES rubric(id));
CREATE TABLE assignment_event (id TEXT PRIMARY KEY, assignment_id TEXT NOT NULL REFERENCES assignment(id) ON DELETE CASCADE,
  student_id TEXT NOT NULL REFERENCES student(id),
  kind TEXT NOT NULL CHECK (kind IN ('opened','started','submitted','graded','returned')), at TEXT NOT NULL);
CREATE TABLE assignment_item (id TEXT PRIMARY KEY, assignment_id TEXT NOT NULL REFERENCES assignment(id) ON DELETE CASCADE,
  position INTEGER NOT NULL, label TEXT NOT NULL, answer_mode TEXT NOT NULL, points REAL);
CREATE TABLE assignment_template (id TEXT PRIMARY KEY, key TEXT NOT NULL UNIQUE, name TEXT NOT NULL,
  definition_json TEXT NOT NULL, source_pack_id TEXT, household_id TEXT REFERENCES household(id));
CREATE TABLE attachment (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  owner_type TEXT NOT NULL, owner_id TEXT NOT NULL, blob_hash TEXT NOT NULL, mime TEXT NOT NULL,
  bytes INTEGER NOT NULL, original_name TEXT, created_at TEXT NOT NULL);
CREATE TABLE audit_log (id TEXT PRIMARY KEY, at TEXT NOT NULL, user_id TEXT, action TEXT NOT NULL,
  target TEXT, detail_json TEXT, household_id TEXT);
CREATE TABLE block_category (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  key TEXT NOT NULL, label TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('academic','together','life','physical','meal','outdoor','enrichment','coop','appointment')),
  student_id TEXT REFERENCES student(id), color_bg TEXT NOT NULL, color_fg TEXT NOT NULL,
  compliance_subjects_json TEXT NOT NULL DEFAULT '[]', source_pack_id TEXT, UNIQUE (household_id, key));
CREATE TABLE block_exception (id TEXT PRIMARY KEY, block_id TEXT NOT NULL REFERENCES schedule_block(id) ON DELETE CASCADE,
  occurrence_start TEXT NOT NULL, kind TEXT NOT NULL CHECK (kind IN ('moved','cancelled','status')),
  new_start_at TEXT, new_duration_min INTEGER, status TEXT, UNIQUE (block_id, occurrence_start, kind));
CREATE TABLE block_lane (block_id TEXT NOT NULL REFERENCES schedule_block(id) ON DELETE CASCADE,
  student_id TEXT REFERENCES student(id));
CREATE TABLE block_status_event (id TEXT PRIMARY KEY, block_id TEXT NOT NULL REFERENCES schedule_block(id) ON DELETE CASCADE,
  occurrence_start TEXT NOT NULL, status TEXT NOT NULL CHECK (status IN ('planned','now','done','skipped')), at TEXT NOT NULL);
CREATE TABLE book (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  isbn TEXT, title TEXT NOT NULL, authors TEXT, publisher TEXT, pages INTEGER,
  kind TEXT NOT NULL CHECK (kind IN ('reading','textbook')), cover_attachment_id TEXT, openlibrary_id TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE calendar_account (household_id TEXT NOT NULL REFERENCES household(id),
  provider TEXT NOT NULL CHECK (provider IN ('google','microsoft','caldav')), caldav_url TEXT, caldav_user TEXT,
  expires_at INTEGER, connected_at TEXT NOT NULL, PRIMARY KEY (household_id, provider));
CREATE TABLE calendar_link (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  provider TEXT NOT NULL CHECK (provider IN ('ics_out','google','microsoft','caldav')),
  config_json TEXT NOT NULL, secret_token TEXT, sync_token TEXT, last_synced_at TEXT);
CREATE TABLE code_plugin (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  version TEXT NOT NULL, title TEXT NOT NULL, manifest_json TEXT NOT NULL, wasm_blob TEXT NOT NULL,
  granted_json TEXT NOT NULL DEFAULT '[]', enabled INTEGER NOT NULL DEFAULT 1, installed_at TEXT NOT NULL);
CREATE TABLE college_link (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  requirement_id TEXT NOT NULL REFERENCES college_requirement(id) ON DELETE CASCADE,
  course_id TEXT REFERENCES course(id) ON DELETE CASCADE,
  transcript_entry_id TEXT REFERENCES transcript_entry(id) ON DELETE CASCADE,
  external_result_id TEXT REFERENCES external_result(id) ON DELETE CASCADE,
  CHECK ((CASE WHEN course_id IS NULL THEN 0 ELSE 1 END)
       + (CASE WHEN transcript_entry_id IS NULL THEN 0 ELSE 1 END)
       + (CASE WHEN external_result_id IS NULL THEN 0 ELSE 1 END) = 1));
CREATE TABLE college_requirement (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  target_id TEXT NOT NULL REFERENCES college_target(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('area','total','course','test','document')),
  area TEXT CHECK (area IS NULL OR area IN
    ('english','mathematics','science','social_studies','world_language','computer_science','arts','pe_health','electives','other')),
  lab INTEGER NOT NULL DEFAULT 0 CHECK (lab IN (0,1)), label TEXT NOT NULL DEFAULT '',
  required_units REAL CHECK (required_units IS NULL OR (required_units >= 0 AND required_units <= 40)),
  recommended_units REAL CHECK (recommended_units IS NULL OR (recommended_units >= 0 AND recommended_units <= 40)),
  policy TEXT CHECK (policy IS NULL OR policy IN ('required','recommended','optional','not_considered')),
  ready INTEGER NOT NULL DEFAULT 0 CHECK (ready IN (0,1)), note TEXT NOT NULL DEFAULT '',
  source_url TEXT, checked_on TEXT, position INTEGER NOT NULL DEFAULT 0,
  CHECK (kind <> 'area' OR area IS NOT NULL),
  -- Units are 0–40 on the Total academic units row and 0–8 on every other row (ADR-191).
  CHECK (kind = 'total' OR ((required_units IS NULL OR required_units <= 8)
                            AND (recommended_units IS NULL OR recommended_units <= 8))));
CREATE TABLE college_target (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  student_id TEXT NOT NULL REFERENCES student(id), name TEXT NOT NULL, entry_term TEXT NOT NULL DEFAULT '',
  source_url TEXT NOT NULL CHECK (length(source_url) > 0), checked_on TEXT NOT NULL,
  cds_year TEXT NOT NULL DEFAULT '', notes TEXT NOT NULL DEFAULT '', position INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE comment (id TEXT PRIMARY KEY, target_type TEXT NOT NULL, target_id TEXT NOT NULL,
  anchor_json TEXT, author_id TEXT NOT NULL REFERENCES app_user(id), body TEXT NOT NULL, created_at TEXT NOT NULL);
CREATE TABLE compliance_task (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  requirement_id TEXT NOT NULL REFERENCES requirement(id), student_id TEXT REFERENCES student(id),
  due_on TEXT, status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','done','not_applicable')),
  evidence_json TEXT NOT NULL DEFAULT '[]', completed_at TEXT);
CREATE TABLE comprehension_check (id TEXT PRIMARY KEY, reading_entry_id TEXT NOT NULL REFERENCES reading_entry(id),
  kind TEXT NOT NULL CHECK (kind IN ('questions','narration_audio','narration_text','report')),
  prompt TEXT, submission_id TEXT REFERENCES submission(id),
  status TEXT NOT NULL DEFAULT 'waiting' CHECK (status IN ('waiting','submitted','checked')));
CREATE TABLE consent (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  kind TEXT NOT NULL, version TEXT NOT NULL, subject_id TEXT, granted_by TEXT, granted_at TEXT NOT NULL,
  detail_json TEXT NOT NULL DEFAULT '{}');
CREATE TABLE course (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  subject_id TEXT REFERENCES subject(id), title TEXT NOT NULL, grade_band TEXT,
  grading_scheme TEXT NOT NULL CHECK (grading_scheme IN ('weighted','points','letter','mastery4','complete')),
  weights_json TEXT NOT NULL DEFAULT '{}', textbook_id TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, source_pack_id TEXT, pack_key TEXT, college_prep INTEGER NOT NULL DEFAULT 0 CHECK (college_prep IN (0,1)), level TEXT CHECK (level IS NULL OR level IN ('standard','honors','ap','ib','college','other')), description TEXT NOT NULL DEFAULT '', syllabus TEXT NOT NULL DEFAULT '', materials TEXT NOT NULL DEFAULT '');
CREATE TABLE course_resource (course_id TEXT NOT NULL REFERENCES course(id) ON DELETE CASCADE,
  resource_id TEXT NOT NULL REFERENCES resource(id) ON DELETE CASCADE, added_at TEXT NOT NULL,
  PRIMARY KEY (course_id, resource_id));
CREATE TABLE enrollment (course_id TEXT NOT NULL REFERENCES course(id), student_id TEXT NOT NULL REFERENCES student(id),
  PRIMARY KEY (course_id, student_id));
CREATE TABLE external_event (id TEXT PRIMARY KEY, calendar_link_id TEXT NOT NULL REFERENCES calendar_link(id) ON DELETE CASCADE,
  external_id TEXT NOT NULL, etag TEXT, title TEXT NOT NULL, start_at TEXT NOT NULL, end_at TEXT NOT NULL,
  student_id TEXT, adopted_block_id TEXT, UNIQUE (calendar_link_id, external_id));
CREATE TABLE external_result (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  student_id TEXT NOT NULL REFERENCES student(id), test_name TEXT NOT NULL, subject TEXT,
  taken_on TEXT NOT NULL, scale_score REAL, percentile INTEGER CHECK (percentile IS NULL OR percentile BETWEEN 1 AND 99),
  notes TEXT NOT NULL DEFAULT '', created_by TEXT, created_at TEXT NOT NULL);
CREATE TABLE grade (id TEXT PRIMARY KEY, assignment_id TEXT NOT NULL REFERENCES assignment(id),
  student_id TEXT NOT NULL REFERENCES student(id), score REAL, max_score REAL, mastery_level INTEGER,
  complete INTEGER, feedback TEXT, graded_by TEXT, graded_at TEXT, UNIQUE (assignment_id, student_id));
CREATE TABLE household (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, jurisdiction_id TEXT NOT NULL,
  timezone TEXT NOT NULL, day_start TEXT NOT NULL DEFAULT '08:00', day_end TEXT NOT NULL DEFAULT '15:00',
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, signin_code TEXT);
CREATE TABLE item_attempt (id TEXT PRIMARY KEY,
  assignment_item_id TEXT NOT NULL REFERENCES assignment_item(id) ON DELETE CASCADE,
  student_id TEXT NOT NULL REFERENCES student(id), attempt_no INTEGER NOT NULL,
  result TEXT NOT NULL CHECK (result IN ('correct','incorrect','unchecked')),
  assisted INTEGER NOT NULL DEFAULT 0, at TEXT NOT NULL,
  UNIQUE (assignment_item_id, student_id, attempt_no));
CREATE TABLE jurisdiction (id TEXT PRIMARY KEY, name TEXT NOT NULL, pack_version TEXT NOT NULL,
  last_verified TEXT, verified INTEGER NOT NULL DEFAULT 0, summary TEXT, sources_json TEXT NOT NULL DEFAULT '[]', source_pack_id TEXT);
CREATE TABLE lesson (id TEXT PRIMARY KEY, unit_id TEXT NOT NULL REFERENCES unit(id), student_id TEXT REFERENCES student(id),
  position INTEGER NOT NULL, title TEXT NOT NULL, objectives TEXT, est_minutes INTEGER,
  status TEXT NOT NULL DEFAULT 'planned' CHECK (status IN ('planned','in_progress','done','skipped')),
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE mcp_connection (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  created_by TEXT NOT NULL REFERENCES app_user(id),
  app_name TEXT NOT NULL,
  scope TEXT NOT NULL CHECK (scope IN ('read','draft','admin')),
  transport TEXT NOT NULL CHECK (transport IN ('stdio','http','oauth')),
  token_hash TEXT,
  oauth_client_id TEXT,
  admin_acknowledged_at TEXT,
  created_at TEXT NOT NULL, expires_at TEXT NOT NULL, last_used_at TEXT,
  revoked_at TEXT, revoked_by TEXT,
  CHECK ((transport = 'oauth') = (token_hash IS NULL)),
  CHECK (scope <> 'admin' OR admin_acknowledged_at IS NOT NULL));
CREATE TABLE metric_snapshot (student_id TEXT NOT NULL REFERENCES student(id), metric_key TEXT NOT NULL,
  range_key TEXT NOT NULL, computed_at TEXT NOT NULL, json TEXT NOT NULL,
  PRIMARY KEY (student_id, metric_key, range_key));
CREATE TABLE note (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  student_id TEXT NOT NULL REFERENCES student(id), subject_id TEXT REFERENCES subject(id),
  body TEXT NOT NULL DEFAULT '', on_date TEXT NOT NULL, created_by TEXT, created_at TEXT NOT NULL);
CREATE TABLE pack (id TEXT PRIMARY KEY, kind TEXT NOT NULL, version TEXT NOT NULL, title TEXT NOT NULL,
  manifest_json TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1, installed_at TEXT NOT NULL, household_id TEXT REFERENCES household(id));
CREATE TABLE plugin_call_log (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  plugin_id TEXT NOT NULL, function TEXT NOT NULL, capability TEXT, allowed INTEGER NOT NULL,
  bytes_in INTEGER NOT NULL, bytes_out INTEGER NOT NULL, at TEXT NOT NULL);
CREATE TABLE plugin_definition (id TEXT PRIMARY KEY, plugin_id TEXT NOT NULL, kind TEXT NOT NULL,
  key TEXT NOT NULL, body_json TEXT NOT NULL, household_id TEXT REFERENCES household(id));
CREATE TABLE plugin_delivery (household_id TEXT NOT NULL REFERENCES household(id), plugin_id TEXT NOT NULL,
  event_id TEXT NOT NULL REFERENCES plugin_event(id) ON DELETE CASCADE,
  status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','delivered')),
  attempts INTEGER NOT NULL DEFAULT 0, last_error TEXT, delivered_at TEXT,
  PRIMARY KEY (household_id, plugin_id, event_id));
CREATE TABLE plugin_event (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  seq INTEGER NOT NULL, event TEXT NOT NULL, payload_json TEXT NOT NULL, at TEXT NOT NULL);
CREATE TABLE plugin_install (household_id TEXT NOT NULL REFERENCES household(id), plugin_id TEXT NOT NULL,
  api TEXT NOT NULL, kind TEXT NOT NULL CHECK (kind IN ('content','code')), version TEXT NOT NULL, name TEXT NOT NULL,
  manifest_json TEXT NOT NULL, package_blob TEXT NOT NULL, granted_json TEXT NOT NULL DEFAULT '[]', pending_json TEXT,
  enabled INTEGER NOT NULL DEFAULT 1, paused INTEGER NOT NULL DEFAULT 0, signature_json TEXT NOT NULL DEFAULT '{}',
  installed_at TEXT NOT NULL, updated_at TEXT NOT NULL, event_failures INTEGER NOT NULL DEFAULT 0, config_json TEXT NOT NULL DEFAULT '{}', mcp_allowed INTEGER NOT NULL DEFAULT 0, qualified_ids INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (household_id, plugin_id));
CREATE TABLE plugin_kv (household_id TEXT NOT NULL REFERENCES household(id), plugin_id TEXT NOT NULL,
  key TEXT NOT NULL, value_json TEXT NOT NULL, size INTEGER NOT NULL, updated_at TEXT NOT NULL,
  PRIMARY KEY (household_id, plugin_id, key));
CREATE TABLE portfolio_item (id TEXT PRIMARY KEY, student_id TEXT NOT NULL REFERENCES student(id),
  term_id TEXT REFERENCES term(id), subject_id TEXT REFERENCES subject(id), on_date TEXT NOT NULL,
  source_type TEXT NOT NULL CHECK (source_type IN ('submission','attachment','note')),
  source_id TEXT NOT NULL, caption TEXT, created_at TEXT NOT NULL);
CREATE TABLE program_window (id TEXT PRIMARY KEY, jurisdiction_id TEXT NOT NULL, program TEXT NOT NULL,
  cycle TEXT NOT NULL, status TEXT NOT NULL CHECK (status IN ('projected','announced','open','closed')),
  opens_at TEXT, closes_at TEXT, timezone TEXT NOT NULL, projected_json TEXT, watch_json TEXT NOT NULL DEFAULT '[]',
  links_json TEXT NOT NULL DEFAULT '{}', feed_version TEXT NOT NULL, last_checked_at TEXT NOT NULL);
CREATE TABLE program_window_follow (window_id TEXT NOT NULL, household_id TEXT NOT NULL,
  calendar_block_id TEXT, PRIMARY KEY (window_id, household_id));
CREATE TABLE program_window_history (window_id TEXT NOT NULL REFERENCES program_window(id) ON DELETE CASCADE,
  on_date TEXT NOT NULL, change TEXT NOT NULL);
CREATE TABLE program_window_source (window_id TEXT NOT NULL REFERENCES program_window(id) ON DELETE CASCADE,
  url TEXT NOT NULL, role TEXT NOT NULL, checked_at TEXT NOT NULL, result TEXT NOT NULL);
CREATE TABLE progress_flag (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  student_id TEXT NOT NULL REFERENCES student(id), rule TEXT NOT NULL, fingerprint TEXT NOT NULL,
  flag_json TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('active','snoozed','dismissed','resolved')),
  raised_at TEXT NOT NULL, updated_at TEXT NOT NULL, snoozed_until TEXT, dismissed_by TEXT);
CREATE TABLE reading_entry (id TEXT PRIMARY KEY, student_id TEXT NOT NULL REFERENCES student(id),
  book_id TEXT NOT NULL REFERENCES book(id),
  status TEXT NOT NULL CHECK (status IN ('reading','finished','abandoned')),
  started_on TEXT NOT NULL, finished_on TEXT, rating INTEGER, notes TEXT, read_together INTEGER NOT NULL DEFAULT 0, harder INTEGER NOT NULL DEFAULT 0);
CREATE TABLE reading_session (id TEXT PRIMARY KEY, reading_entry_id TEXT NOT NULL REFERENCES reading_entry(id) ON DELETE CASCADE,
  on_date TEXT NOT NULL, minutes INTEGER, pages INTEGER, chapters INTEGER);
CREATE TABLE requirement (id TEXT PRIMARY KEY, jurisdiction_id TEXT NOT NULL REFERENCES jurisdiction(id),
  key TEXT NOT NULL, level TEXT NOT NULL CHECK (level IN ('required','optional','recommended')),
  kind TEXT NOT NULL CHECK (kind IN ('one_time','annual','periodic','continuous')),
  title TEXT NOT NULL, body TEXT NOT NULL, rule_json TEXT NOT NULL, sources_json TEXT NOT NULL,
  last_verified TEXT, UNIQUE (jurisdiction_id, key));
CREATE TABLE resource (id TEXT PRIMARY KEY, pack_id TEXT NOT NULL, name TEXT NOT NULL, url TEXT NOT NULL,
  description TEXT NOT NULL, cost TEXT NOT NULL, grades TEXT, subjects_json TEXT NOT NULL, formats_json TEXT NOT NULL,
  approaches_json TEXT NOT NULL DEFAULT '[]', license TEXT, link_status TEXT NOT NULL DEFAULT 'unchecked',
  link_checked_at TEXT, source_pack_id TEXT, household_id TEXT REFERENCES household(id));
CREATE TABLE rhythm (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id), name TEXT NOT NULL);
CREATE TABLE rhythm_block (id TEXT PRIMARY KEY, rhythm_id TEXT NOT NULL REFERENCES rhythm(id) ON DELETE CASCADE,
  title TEXT NOT NULL, category_id TEXT NOT NULL REFERENCES block_category(id),
  start_time TEXT NOT NULL, duration_min INTEGER NOT NULL, lanes_json TEXT NOT NULL);
CREATE TABLE rubric (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  title TEXT NOT NULL, criteria_json TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE schedule_block (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  title TEXT NOT NULL, category_id TEXT NOT NULL REFERENCES block_category(id),
  start_at TEXT NOT NULL, duration_min INTEGER NOT NULL CHECK (duration_min > 0),
  rrule TEXT, timezone TEXT NOT NULL, lesson_id TEXT REFERENCES lesson(id), assignment_id TEXT,
  pinned INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'planned' CHECK (status IN ('planned','now','done','skipped')),
  notes TEXT, source TEXT NOT NULL DEFAULT 'local' CHECK (source IN ('local','external','program')),
  external_event_id TEXT, rhythm_apply_key TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, source_pack_id TEXT, deleted_at TEXT);
CREATE TABLE session (id TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES app_user(id),
  created_at TEXT NOT NULL, expires_at TEXT NOT NULL, device TEXT, csrf_token TEXT NOT NULL);
CREATE TABLE setting (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE structure_event (id TEXT PRIMARY KEY, node_id TEXT NOT NULL REFERENCES structure_node(id) ON DELETE CASCADE,
  student_id TEXT NOT NULL REFERENCES student(id),
  kind TEXT NOT NULL CHECK (kind IN ('todo','in_progress','done')), at TEXT NOT NULL);
CREATE TABLE structure_node (id TEXT PRIMARY KEY, textbook_id TEXT NOT NULL REFERENCES textbook(id) ON DELETE CASCADE,
  parent_id TEXT REFERENCES structure_node(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('part','chapter','section','problem_set','page_range','lesson_step')),
  position INTEGER NOT NULL, number TEXT, title TEXT, numbering TEXT, problem_count INTEGER,
  page_from INTEGER, page_to INTEGER,
  status TEXT NOT NULL DEFAULT 'todo' CHECK (status IN ('todo','in_progress','done')));
CREATE TABLE student (
  id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  display_name TEXT NOT NULL, birthdate TEXT NOT NULL, grade_label TEXT, color TEXT NOT NULL,
  simplified_mode INTEGER NOT NULL DEFAULT 0, can_see_grades INTEGER NOT NULL DEFAULT 1,
  can_self_mark INTEGER NOT NULL DEFAULT 1, archived INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, previously_enrolled INTEGER NOT NULL DEFAULT 0, homeschool_start TEXT);
CREATE TABLE student_goal (student_id TEXT PRIMARY KEY REFERENCES student(id),
  household_id TEXT NOT NULL REFERENCES household(id), colleges TEXT NOT NULL DEFAULT '',
  after_school TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL);
CREATE TABLE study (id TEXT PRIMARY KEY, pack_id TEXT NOT NULL, title TEXT NOT NULL, authors TEXT NOT NULL,
  venue TEXT, year INTEGER, evidence_label TEXT NOT NULL, design TEXT, categories_json TEXT NOT NULL,
  summary TEXT NOT NULL, url TEXT, doi TEXT, source_pack_id TEXT, household_id TEXT REFERENCES household(id));
CREATE TABLE subject (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  name TEXT NOT NULL, compliance_subjects_json TEXT NOT NULL DEFAULT '[]', area TEXT CHECK (area IS NULL OR area IN
  ('english','mathematics','science','social_studies','world_language','computer_science','arts','pe_health','electives','other')));
CREATE TABLE submission (id TEXT PRIMARY KEY, assignment_id TEXT NOT NULL REFERENCES assignment(id),
  student_id TEXT NOT NULL REFERENCES student(id), text_body TEXT, steps_done_json TEXT NOT NULL DEFAULT '[]',
  status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','submitted','returned','graded')),
  submitted_at TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL, self_check TEXT CHECK (self_check IN ('checking','done')));
CREATE TABLE submission_answer (id TEXT PRIMARY KEY, submission_id TEXT NOT NULL REFERENCES submission(id) ON DELETE CASCADE,
  assignment_item_id TEXT NOT NULL REFERENCES assignment_item(id), value TEXT,
  auto_result TEXT NOT NULL DEFAULT 'unchecked' CHECK (auto_result IN ('correct','incorrect','unchecked')), fixed INTEGER NOT NULL DEFAULT 0);
CREATE TABLE term (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  name TEXT NOT NULL, start_date TEXT NOT NULL, end_date TEXT NOT NULL, school_days TEXT NOT NULL DEFAULT 'MO,TU,WE,TH,FR',
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE term_break (id TEXT PRIMARY KEY, term_id TEXT NOT NULL REFERENCES term(id),
  name TEXT NOT NULL, start_date TEXT NOT NULL, end_date TEXT NOT NULL);
CREATE TABLE textbook (id TEXT PRIMARY KEY, book_id TEXT NOT NULL REFERENCES book(id),
  student_id TEXT NOT NULL REFERENCES student(id), course_id TEXT REFERENCES course(id),
  series TEXT, series_position INTEGER,
  status TEXT NOT NULL CHECK (status IN ('in_use','finished','queued')),
  started_on TEXT, finished_on TEXT, pace_units_per_week INTEGER NOT NULL DEFAULT 4,
  companions_json TEXT NOT NULL DEFAULT '[]', structure_pack_id TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE transcript_entry (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  student_id TEXT NOT NULL REFERENCES student(id), course_id TEXT REFERENCES course(id),
  school_year TEXT NOT NULL, grade_label TEXT, title TEXT NOT NULL, final_grade TEXT NOT NULL DEFAULT '',
  credits REAL NOT NULL DEFAULT 0 CHECK (credits >= 0), notes TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL, area TEXT CHECK (area IS NULL OR area IN
  ('english','mathematics','science','social_studies','world_language','computer_science','arts','pe_health','electives','other')), level TEXT CHECK (level IS NULL OR level IN ('standard','honors','ap','ib','college','other')), where_taken TEXT CHECK (where_taken IS NULL OR where_taken IN ('home','coop','online','dual_enrollment','other')), provider TEXT NOT NULL DEFAULT '', counts_for_hs INTEGER NOT NULL DEFAULT 0 CHECK (counts_for_hs IN (0,1)), completed INTEGER NOT NULL DEFAULT 1 CHECK (completed IN (0,1)), college_prep INTEGER NOT NULL DEFAULT 0 CHECK (college_prep IN (0,1)), is_lab INTEGER NOT NULL DEFAULT 0 CHECK (is_lab IN (0,1)), description TEXT NOT NULL DEFAULT '', syllabus TEXT NOT NULL DEFAULT '', materials TEXT NOT NULL DEFAULT '', UNIQUE (student_id, course_id, school_year));
CREATE TABLE transcript_meta (student_id TEXT PRIMARY KEY REFERENCES student(id),
  household_id TEXT NOT NULL REFERENCES household(id), gpa TEXT NOT NULL DEFAULT '',
  gpa_scale TEXT NOT NULL DEFAULT '', grading_scale TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL);
CREATE TABLE tutor_hint (id TEXT PRIMARY KEY, session_id TEXT NOT NULL REFERENCES tutor_session(id) ON DELETE CASCADE,
  student_id TEXT NOT NULL REFERENCES student(id), assignment_id TEXT NOT NULL, problem_label TEXT NOT NULL,
  assignment_item_id TEXT REFERENCES assignment_item(id) ON DELETE SET NULL,
  at TEXT NOT NULL, replaced INTEGER NOT NULL DEFAULT 0);
CREATE TABLE tutor_off (household_id TEXT NOT NULL REFERENCES household(id),
  target_type TEXT NOT NULL CHECK (target_type IN ('course','assignment')), target_id TEXT NOT NULL,
  created_at TEXT NOT NULL, PRIMARY KEY (target_type, target_id));
CREATE TABLE tutor_session (id TEXT PRIMARY KEY, student_id TEXT NOT NULL REFERENCES student(id), assignment_id TEXT,
  feature_key TEXT NOT NULL, started_at TEXT NOT NULL, ended_at TEXT, transcript_json TEXT NOT NULL DEFAULT '[]',
  hints_used INTEGER NOT NULL DEFAULT 0, on_date TEXT, last_at TEXT, active_seconds INTEGER NOT NULL DEFAULT 0, withheld_json TEXT NOT NULL DEFAULT '[]', blocked INTEGER NOT NULL DEFAULT 0, busy_since TEXT);
CREATE TABLE unit (id TEXT PRIMARY KEY, course_id TEXT NOT NULL REFERENCES course(id), position INTEGER NOT NULL, title TEXT NOT NULL);
CREATE TABLE work_time (assignment_id TEXT NOT NULL REFERENCES assignment(id) ON DELETE CASCADE,
  student_id TEXT NOT NULL REFERENCES student(id), on_date TEXT NOT NULL,
  active_seconds INTEGER NOT NULL DEFAULT 0, last_beat_at TEXT,
  PRIMARY KEY (assignment_id, student_id, on_date));
CREATE VIEW active_install AS SELECT household_id, plugin_id FROM plugin_install WHERE enabled = 1 AND paused = 0;
