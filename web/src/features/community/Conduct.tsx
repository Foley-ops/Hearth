import { Link } from 'react-router';
import { Card } from '../../components';
import { t } from '../../i18n';

const RULES = ['parents', 'kind', 'places', 'selling', 'privacy', 'report'] as const;

/** `/community/conduct`: the code of conduct every guardian agrees to before signing in. */
export function ConductPage() {
  return (
    <main className="page" data-no-translate>
      <header className="page-header">
        <div className="titles">
          <Link className="eyebrow" to="/community">
            {t('community.title')}
          </Link>
          <h1>{t('conduct.title')}</h1>
        </div>
      </header>
      <Card>
        <p>{t('conduct.intro')}</p>
        <ol className="conduct">
          {RULES.map((r) => (
            <li key={r}>
              <span className="strong">{t(`conduct.${r}_title`)}</span> {t(`conduct.${r}_body`)}
            </li>
          ))}
        </ol>
        <p className="muted small">{t('conduct.enforcement')}</p>
      </Card>
    </main>
  );
}
