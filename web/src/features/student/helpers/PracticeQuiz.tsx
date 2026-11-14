import { useEffect, useId, useRef, useState } from 'react';
import { call, type ApiError } from '../../../api/call';
import { Button, Pill } from '../../../components';
import { t } from '../../../i18n';
import type { QuizAnswerResult, QuizQuestion, QuizStart } from './useHelpers';
import './helpers.css';

/**
 * The practice quiz (S352, ADR-152): a short self-check on the assignment's part of the book. The
 * server makes it and keeps the answers; the page shows each answer and why only after the student
 * checks hers, and the score comes from the server. Never graded.
 */
export function PracticeQuiz({ assignmentId, onClose }: { assignmentId: string; onClose(): void }) {
  const titleId = useId();
  const panel = useRef<HTMLElement>(null);
  const [quiz, setQuiz] = useState<QuizStart | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [results, setResults] = useState<Record<number, QuizAnswerResult>>({});
  const [flagged, setFlagged] = useState(false);
  const started = useRef(false);

  const start = async () => {
    setPending(true);
    setError(null);
    setResults({});
    setFlagged(false);
    try {
      setQuiz(await call<QuizStart>('helper.quiz.start', { assignmentId }));
    } catch (err) {
      setQuiz(null);
      setError((err as ApiError).message);
    } finally {
      setPending(false);
    }
  };
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    void start();
    panel.current?.scrollIntoView?.({ block: 'nearest' });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const check = async (q: QuizQuestion, response: string) => {
    if (!quiz || !response.trim()) return;
    try {
      const r = await call<QuizAnswerResult>('helper.quiz.answer', {
        sessionId: quiz.sessionId,
        index: q.index,
        response: response.trim(),
      });
      setResults((x) => ({ ...x, [q.index]: r }));
    } catch (err) {
      setError((err as ApiError).message);
    }
  };
  const last = Object.values(results)
    .sort((a, b) => a.score.answered - b.score.answered)
    .pop();
  const done = last?.done ?? false;
  const flag = async () => {
    if (!quiz) return;
    await call('helper.flag', { sessionId: quiz.sessionId, turn: quiz.turn }).catch(() => undefined);
    setFlagged(true);
  };

  return (
    <section className="card helper-panel quiz-panel" aria-labelledby={titleId} ref={panel}>
      <div className="card-head">
        <div className="helper-title">
          <Pill tone="primary">{t('helper.label')}</Pill>
          <h2 id={titleId}>{quiz?.title ?? t('helper.quiz')}</h2>
        </div>
        <Button onClick={onClose}>{t('helper.close')}</Button>
      </div>
      <p className="small muted">{t('helper.quizIntro')}</p>
      {quiz && (
        <ol className="quiz-list">
          {quiz.questions.map((q) => (
            <QuestionRow key={`${quiz.sessionId}-${q.index}`} q={q} result={results[q.index]} onCheck={check} />
          ))}
        </ol>
      )}
      {last && (
        <p className="strong" role="status">
          {t('helper.quizScore', { right: last.score.right, total: last.score.total })}
        </p>
      )}
      <div className="row wrap">
        {(done || error) && !pending && (
          <Button variant="primary" onClick={() => void start()}>
            {t('helper.quizAgain')}
          </Button>
        )}
        {quiz && (
          <Button onClick={() => void flag()} disabled={flagged}>
            {t('helper.looksWrong')}
          </Button>
        )}
      </div>
      <p className="small muted" role="status">
        {pending ? t('helper.thinking') : (error ?? (flagged ? t('helper.flagged') : t('helper.mayBeWrong')))}
      </p>
    </section>
  );
}

function QuestionRow({
  q,
  result,
  onCheck,
}: {
  q: QuizQuestion;
  result?: QuizAnswerResult;
  onCheck(q: QuizQuestion, response: string): Promise<void>;
}) {
  const [value, setValue] = useState('');
  const id = useId();
  const n = q.index + 1;
  const answered = !!result;
  return (
    <li className="quiz-q">
      {q.kind === 'choice' ? (
        <fieldset disabled={answered}>
          <legend>
            {n}. {q.text}
          </legend>
          {(q.choices ?? []).map((c) => (
            <label key={c} className="quiz-choice">
              <input type="radio" name={id} value={c} checked={value === c} onChange={() => setValue(c)} />
              <span>{c}</span>
            </label>
          ))}
        </fieldset>
      ) : (
        <div className="stack">
          <p className="strong" id={`${id}-q`}>
            {n}. {q.text}
          </p>
          <label className="visually-hidden" htmlFor={`${id}-a`}>
            {t('helper.quizAnswerFor', { n })}
          </label>
          <input
            id={`${id}-a`}
            className="input"
            value={value}
            maxLength={60}
            disabled={answered}
            onChange={(e) => setValue(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') void onCheck(q, value);
            }}
          />
        </div>
      )}
      {!answered ? (
        <Button
          className="helper-btn"
          aria-label={t('helper.quizCheckN', { n })}
          disabled={!value.trim()}
          onClick={() => void onCheck(q, value)}
        >
          {t('helper.quizCheck')}
        </Button>
      ) : (
        <div className="stack">
          <p className={result.correct ? 'quiz-result right' : 'quiz-result'}>
            {result.correct ? t('helper.quizRight') : t('helper.quizNotQuite', { answer: result.answer })}
          </p>
          {result.why && <p className="small muted">{result.why}</p>}
        </div>
      )}
    </li>
  );
}
