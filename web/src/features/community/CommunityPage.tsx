import { useState, type FormEvent } from 'react';
import { Link } from 'react-router';
import { call, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, Checkbox, EmptyState, Field, useToast } from '../../components';
import { t } from '../../i18n';
import { shortDate } from '../../lib/time';
import './community.css';

export interface CommunityStatus {
  configured: boolean;
  homeserver: string | null;
  signedIn: boolean;
  userId: string | null;
}

interface Room {
  roomId: string;
  name: string | null;
  topic: string | null;
}

type Shared =
  | { kind: 'event'; title: string; start: string; end: string; location?: string | null }
  | { kind: 'pack'; packId: string; title: string; version: string; dataBase64: string }
  | { kind: 'lesson'; title: string; objectives?: string | null; estMinutes?: number | null };

interface Message {
  eventId: string;
  sender: string;
  body: string;
  ts: number;
  hearth?: Shared;
}

interface Pack {
  id: string;
  name: string;
  kind: string;
}

function SignIn({ homeserver, onDone }: { homeserver: string; onDone: () => void }) {
  const [error, setError] = useState<string | null>(null);
  const submit = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    try {
      await call('community.signIn', {
        username: f.get('username'),
        password: f.get('password'),
        acceptConduct: f.get('acceptConduct') === 'on',
      });
      onDone();
    } catch (err) {
      setError((err as ApiError).message);
    }
  };
  return (
    <Card title={t('community.signInTitle')}>
      <p className="muted small">{t('community.signInBody', { server: homeserver })}</p>
      <form className="community-form" onSubmit={submit}>
        <Field label={t('community.username')} name="username" autoComplete="username" required />
        <Field
          label={t('community.password')}
          name="password"
          type="password"
          autoComplete="current-password"
          required
        />
        <Checkbox name="acceptConduct" required label={t('community.acceptConduct')} />
        <Link to="/community/conduct">{t('community.readConduct')}</Link>
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
        <Button variant="primary" type="submit">
          {t('community.signIn')}
        </Button>
      </form>
    </Card>
  );
}

function SharedCard({ s }: { s: Shared }) {
  const toast = useToast();
  const [done, setDone] = useState(false);
  const act = async (fn: () => Promise<unknown>, msg: string) => {
    try {
      await fn();
      setDone(true);
      toast.show(msg);
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  if (s.kind === 'event') {
    return (
      <div className="shared-card">
        <span className="strong">{s.title}</span>
        <span className="small muted">
          {shortDate(s.start.slice(0, 10))} · {s.start.slice(11, 16)}–{s.end.slice(11, 16)}
          {s.location ? ` · ${s.location}` : ''}
        </span>
        <Button
          size="small"
          disabled={done}
          onClick={() =>
            void act(
              () => call('community.addEvent', { title: s.title, start: s.start, end: s.end, location: s.location }),
              t('community.added', { title: s.title }),
            )
          }
        >
          {done ? t('community.onCalendar') : t('community.addToCalendar')}
          <span className="visually-hidden">{`: ${s.title}`}</span>
        </Button>
      </div>
    );
  }
  if (s.kind === 'pack') {
    return (
      <div className="shared-card">
        <span className="strong">
          {s.title} {s.version}
        </span>
        <span className="small muted">{t('community.packNote')}</span>
        <Button
          size="small"
          disabled={done}
          onClick={() =>
            void act(
              async () => {
                try {
                  return await call('pack.install', { dataBase64: s.dataBase64 });
                } catch (err) {
                  // Packs shared by other parents are usually unsigned: the guardian decides (§10).
                  const e = err as ApiError;
                  if (
                    e.details?.field !== 'unsigned' ||
                    !window.confirm(`${e.message}

${t('plugins.installAnyway')}?`)
                  )
                    throw err;
                  return call('pack.install', { dataBase64: s.dataBase64, allowUnsigned: true });
                }
              },
              t('plugins.installed', { title: s.title }),
            )
          }
        >
          {done ? t('community.installed') : t('community.installPack')}
          <span className="visually-hidden">{`: ${s.title}`}</span>
        </Button>
      </div>
    );
  }
  return (
    <div className="shared-card">
      <span className="strong">{s.title}</span>
      {s.objectives && <span className="small">{s.objectives}</span>}
      {s.estMinutes != null && <span className="small muted">{t('community.minutes', { n: s.estMinutes })}</span>}
    </div>
  );
}

function MessageActions({
  m,
  roomId,
  moderator,
  onDone,
}: {
  m: Message;
  roomId: string;
  moderator: boolean;
  onDone: () => void;
}) {
  const toast = useToast();
  const act = async (command: string, payload: Record<string, unknown>, msg: string) => {
    try {
      await call(command, payload);
      toast.show(msg);
      onDone();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  const who = `: ${m.sender}`;
  return (
    <span className="row message-actions">
      <Button
        size="small"
        onClick={() => {
          const reason = window.prompt(t('community.reportReason')) ?? '';
          void act('community.report', { roomId, eventId: m.eventId, reason }, t('community.reported'));
        }}
      >
        {t('community.report')}
        <span className="visually-hidden">{who}</span>
      </Button>
      <Button
        size="small"
        onClick={() => void act('community.block', { userId: m.sender }, t('community.blockedMsg', { who: m.sender }))}
      >
        {t('community.block')}
        <span className="visually-hidden">{who}</span>
      </Button>
      {moderator && (
        <>
          <Button
            size="small"
            onClick={() =>
              void act('community.takeDown', { roomId, eventId: m.eventId, reason: '' }, t('community.takenDown'))
            }
          >
            {t('community.takeDown')}
            <span className="visually-hidden">{who}</span>
          </Button>
          <Button
            size="small"
            onClick={() =>
              void act(
                'community.removeMember',
                { roomId, userId: m.sender, reason: '' },
                t('community.removed', { who: m.sender }),
              )
            }
          >
            {t('community.remove')}
            <span className="visually-hidden">{who}</span>
          </Button>
        </>
      )}
    </span>
  );
}

function RoomView({ room, me }: { room: Room; me: string | null }) {
  const toast = useToast();
  const level = useCommand<{ level: number; moderator: boolean }>('community.myLevel', { roomId: room.roomId });
  const moderator = !!level.data?.moderator;
  const messages = useCommand<Message[]>('community.messages', { roomId: room.roomId }, { refetchInterval: 15_000 });
  const packs = useCommand<Pack[]>('pack.list', {});
  const [text, setText] = useState('');
  const [panel, setPanel] = useState<'none' | 'event' | 'pack' | 'lesson'>('none');
  const lessons = useCommand<{ id: string; title: string }[]>('lesson.list', {}, { enabled: panel === 'lesson' });
  const run = async (fn: () => Promise<unknown>) => {
    try {
      await fn();
      setPanel('none');
      await messages.refetch();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  const postEvent = (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    const offset = (d: Date) => {
      const m = -d.getTimezoneOffset();
      const sign = m >= 0 ? '+' : '-';
      const a = Math.abs(m);
      return `${sign}${String(Math.floor(a / 60)).padStart(2, '0')}:${String(a % 60).padStart(2, '0')}`;
    };
    const at = (time: string) => {
      const local = `${f.get('date')}T${time}:00`;
      return `${local}${offset(new Date(local))}`;
    };
    void run(() =>
      call('community.shareEvent', {
        roomId: room.roomId,
        title: f.get('title'),
        start: at(String(f.get('from'))),
        end: at(String(f.get('to'))),
        location: f.get('location') || null,
      }),
    );
  };
  return (
    <Card title={room.name ?? t('community.unnamed')} className="room-card">
      {room.topic && <p className="muted small">{room.topic}</p>}
      <ol className="messages" aria-label={t('community.messagesLabel', { room: room.name ?? '' })}>
        {(messages.data ?? []).map((m) => (
          <li key={m.eventId} className={m.sender === me ? 'mine' : ''}>
            <span className="small muted">{m.sender}</span>
            {m.hearth ? <SharedCard s={m.hearth} /> : <span>{m.body}</span>}
            {m.sender !== me && (
              <MessageActions m={m} roomId={room.roomId} moderator={moderator} onDone={() => void messages.refetch()} />
            )}
          </li>
        ))}
      </ol>
      {messages.data && messages.data.length === 0 && <EmptyState>{t('community.noMessages')}</EmptyState>}
      <form
        className="row composer"
        onSubmit={(e) => {
          e.preventDefault();
          void run(() => call('community.send', { roomId: room.roomId, body: text })).then(() => setText(''));
        }}
      >
        <Field label={t('community.message')} value={text} onChange={(e) => setText(e.target.value)} />
        <Button variant="primary" type="submit" disabled={text.trim() === ''}>
          {t('community.send')}
        </Button>
        <Button aria-expanded={panel === 'event'} onClick={() => setPanel(panel === 'event' ? 'none' : 'event')}>
          {t('community.postEvent')}
        </Button>
        <Button aria-expanded={panel === 'pack'} onClick={() => setPanel(panel === 'pack' ? 'none' : 'pack')}>
          {t('community.sharePack')}
        </Button>
        <Button aria-expanded={panel === 'lesson'} onClick={() => setPanel(panel === 'lesson' ? 'none' : 'lesson')}>
          {t('community.shareLesson')}
        </Button>
      </form>
      {panel === 'lesson' && (
        <div className="community-form">
          {(lessons.data ?? []).slice(0, 30).map((l) => (
            <Button
              key={l.id}
              size="small"
              onClick={() => void run(() => call('community.shareLesson', { roomId: room.roomId, lessonId: l.id }))}
            >
              {t('community.shareThis', { title: l.title })}
            </Button>
          ))}
        </div>
      )}
      {moderator && (
        <form
          className="community-form"
          onSubmit={(e) => {
            e.preventDefault();
            const f = new FormData(e.currentTarget);
            void run(() =>
              call('community.setModerator', { roomId: room.roomId, userId: f.get('userId'), moderator: true }),
            );
            e.currentTarget.reset();
          }}
        >
          <Field label={t('community.makeModerator')} name="userId" hint={t('community.parentIdHint')} required />
          <Button type="submit">{t('community.addModerator')}</Button>
        </form>
      )}
      {panel === 'event' && (
        <form className="community-form" onSubmit={postEvent}>
          <Field label={t('community.eventTitle')} name="title" required />
          <Field label={t('community.date')} name="date" type="date" required />
          <Field label={t('community.from')} name="from" type="time" required />
          <Field label={t('community.to')} name="to" type="time" required />
          <Field label={t('community.location')} name="location" hint={t('community.locationHint')} />
          <Button variant="primary" type="submit">
            {t('community.post')}
          </Button>
        </form>
      )}
      {panel === 'pack' && (
        <div className="community-form">
          {(packs.data ?? []).filter((p) => p.kind === 'content').length === 0 && (
            <EmptyState>{t('community.noPacks')}</EmptyState>
          )}
          {(packs.data ?? [])
            .filter((p) => p.kind === 'content')
            .map((p) => (
              <Button
                key={p.id}
                size="small"
                onClick={() => void run(() => call('community.sharePack', { roomId: room.roomId, packId: p.id }))}
              >
                {t('community.shareThis', { title: p.name })}
              </Button>
            ))}
        </div>
      )}
    </Card>
  );
}

/** `/community`: guardian-only groups, direct messages, local events and shared packs. */
export function CommunityPage() {
  const status = useCommand<CommunityStatus>('community.status', {});
  const s = status.data;
  const rooms = useCommand<Room[]>('community.rooms', {}, { enabled: !!s?.signedIn });
  const [picked, setPicked] = useState<string | null>(null);
  const createGroup = useMutationCommand<{ roomId: string }>('community.createGroup', ['community.']);
  const startDirect = useMutationCommand<{ roomId: string }>('community.startDirect', ['community.']);
  const signOut = useMutationCommand('community.signOut', ['community.']);
  const list = rooms.data ?? [];
  const room = list.find((r) => r.roomId === picked) ?? list[0];
  return (
    <main className="page" data-no-translate>
      <header className="page-header">
        <div className="titles">
          <span className="eyebrow">{t('community.eyebrow')}</span>
          <h1>{t('community.title')}</h1>
        </div>
        {s?.signedIn && (
          <Button onClick={() => signOut.mutate({})}>
            {t('community.signOut')}
            <span className="visually-hidden">{` ${s.userId ?? ''}`}</span>
          </Button>
        )}
      </header>
      <p className="muted small">
        {t('community.body')} <Link to="/community/conduct">{t('community.conductLink')}</Link>
      </p>
      {s && !s.configured && <EmptyState>{t('community.notConfigured')}</EmptyState>}
      {s?.configured && !s.signedIn && <SignIn homeserver={s.homeserver ?? ''} onDone={() => void status.refetch()} />}
      {s?.signedIn && (
        <div className="community-layout">
          <Card title={t('community.rooms')} as="aside">
            {list.length === 0 && <EmptyState>{t('community.noRooms')}</EmptyState>}
            <ul className="room-list">
              {list.map((r) => (
                <li key={r.roomId}>
                  <button type="button" aria-pressed={r.roomId === room?.roomId} onClick={() => setPicked(r.roomId)}>
                    {r.name ?? t('community.unnamed')}
                  </button>
                </li>
              ))}
            </ul>
            <form
              className="community-form"
              onSubmit={(e) => {
                e.preventDefault();
                const f = new FormData(e.currentTarget);
                createGroup.mutate(
                  { name: f.get('name'), topic: f.get('topic') || null },
                  { onSuccess: (r) => setPicked(r.roomId) },
                );
                e.currentTarget.reset();
              }}
            >
              <Field label={t('community.groupName')} name="name" required />
              <Field label={t('community.groupTopic')} name="topic" />
              <Button type="submit">{t('community.newGroup')}</Button>
            </form>
            <form
              className="community-form"
              onSubmit={(e) => {
                e.preventDefault();
                const f = new FormData(e.currentTarget);
                startDirect.mutate({ userId: f.get('userId') }, { onSuccess: (r) => setPicked(r.roomId) });
                e.currentTarget.reset();
              }}
            >
              <Field label={t('community.parentId')} name="userId" hint={t('community.parentIdHint')} required />
              <Button type="submit">{t('community.message_parent')}</Button>
            </form>
          </Card>
          {room && <RoomView key={room.roomId} room={room} me={s.userId} />}
        </div>
      )}
    </main>
  );
}
