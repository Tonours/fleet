import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { dated } from './board';
import { ordersOf, span, type Improvement } from './factory';
import { admissions, causes, interval, measure, metrics, number, outcomes, reasons, remedies, variations, type Diagnostics, type Metric, type Replay, type Sample } from './learning';

function Reading({ sample, metric }: { sample: Sample; metric: Metric }) {
  const range = interval(metric, sample);
  return (
    <span className="grid content-start tabular-nums">
      {measure(metric, sample)}
      {range && <span className="text-xs/5 text-muted-foreground">{range}</span>}
    </span>
  );
}

function Totals({ sample, scanned = sample.orders }: { sample: Sample; scanned?: number }) {
  const { elapsed, cost } = sample;
  const known = scanned === 0 ? 0 : sample.metrics.attention?.eligible || undefined;
  const counts = [
    ['Versions remises', sample.submissions], ['Relectures', sample.reviews],
    ['Relances', sample.retries], ['Contestations', sample.contested],
  ];
  return (
    <p className="m-0 text-sm/5 text-muted-foreground">
      {counts.map(([name, count]) => `${name} (${count})`).join(' · ')}.{' '}
      {known != null ? `Questions consignées sur ${ordersOf(known)} (${sample.questions}).` : 'Nombre de questions inconnu.'}
      {sample.unruled > 0 && ` ${ordersOf(sample.unruled)} sans contrôle obligatoire établi.`}
      {' '}{elapsed.known > 0 && `Durée cumulée de ${span(elapsed.ms)} pour ${ordersOf(elapsed.known)}. `}
      {cost.whole > 0 && `${number(cost.tokens)} jetons hors cache pour ${ordersOf(cost.whole)}. `}
      {cost.partial > 0 && `Coût incomplet pour ${ordersOf(cost.partial)}. `}
      {cost.missing > 0 && `Coût absent pour ${ordersOf(cost.missing)}.`}
      {' '}{admissions(sample)}
    </p>
  );
}

const pilotText = {
  reopen: 'Au moins deux échecs viennent du plan. Réexamine le pilote.',
  undecided: 'Les causes encore inconnues peuvent changer la décision.',
  monitor: 'Le seuil de deux échecs liés au plan n’est pas atteint.',
};

function labels(counts: Partial<Record<string, number>>, names: Record<string, string>) {
  return Object.entries(counts)
    .flatMap(([key, n]) => n !== undefined && n > 0 ? [`${names[key] ?? key} (${n})`] : [])
    .join(' · ');
}

function PlanPilot({ pilot }: Pick<Diagnostics, 'pilot'>) {
  if (!pilot.orders) return null;
  return (
    <section aria-label="Pilote des plans" className="text-sm/5">
      <h4 className="m-0 text-sm font-medium">Pilote des plans</h4>
      <p className="m-0">Plans ({pilot.planned} sur {pilot.orders}) · Échecs attribués au plan ({pilot.failures}) · Causes à déterminer ({pilot.unknown})</p>
      <p className="m-0 text-muted-foreground">{pilotText[pilot.decision]}</p>
    </section>
  );
}

export function Observations({ sample }: { sample: Diagnostics }) {
  const { pilot } = sample;
  if (!sample.orders) return <PlanPilot pilot={pilot} />;
  const why = labels(sample.causes, causes);
  return (
    <Disclosure summary={`Mesures sur ${ordersOf(sample.orders)} terminé${sample.orders > 1 ? 's' : ''}${sample.truncated ? ' · historique limité' : ''}`}>
      <div className="grid min-w-0 gap-4 text-sm/5">
        <p className="m-0">{labels(sample.outcomes, { ...outcomes, abandoned: 'Abandon' })} · Reprises après abandon ({sample.restarted})</p>
        {why && <p className="m-0">Causes attribuées · {why}</p>}
        {sample.recurring.length > 0 && (
          <section aria-label="Récurrences">
            <h4 className="m-0 text-sm font-medium">Ce qui revient</h4>
            {sample.recurring.map(({ metric, affected, projects }) => (
              <p key={metric} className="m-0">{metrics[metric]} · {ordersOf(affected)} · {projects.join(', ')}</p>
            ))}
          </section>
        )}
        <table className="w-full table-fixed text-left">
          <caption className="mb-1 text-left text-muted-foreground">Cas observés sur les ordres évaluables. La plage à 95 % indique l’incertitude.</caption>
          <thead><tr><th className="w-5/12 font-medium">Indicateur</th><th className="font-medium">Mesure</th><th className="w-1/4 text-right font-medium">Inconnus</th></tr></thead>
          <tbody>
            {(Object.keys(metrics) as Metric[]).map((metric) => (
              <tr key={metric} className="border-t border-border align-top">
                <th scope="row" className="py-1 pr-1 font-normal">{metrics[metric]}</th>
                <td className="py-1"><Reading sample={sample} metric={metric} /></td>
                <td className="py-1 text-right tabular-nums">{sample.metrics[metric]?.unknown ?? sample.orders}</td>
              </tr>
            ))}
          </tbody>
        </table>
        <Totals sample={sample} />
        <PlanPilot pilot={pilot} />
      </div>
    </Disclosure>
  );
}

export function Comparison({ one }: { one: Improvement }) {
  const { learning, metric, remedy } = one;
  if (!learning) return null;
  const { comparison, horizon, guardrails } = learning;
  if (!comparison || !metric) return <p className="m-0 text-muted-foreground">Aucun indicateur défini dans cette analyse.</p>;
  const { before, after, trigger } = comparison;
  const mixed = variations(comparison.provenance);
  const rows = [...new Set([metric, ...guardrails, 'attention' as const, 'cost' as const])];
  return (
    <div className="min-w-0 text-sm/5">
      <p className="m-0 font-medium">{remedy && `${remedies[remedy]} · `}{metrics[metric]}</p>
      <Disclosure summary={after ? `Après activation · ${after.orders}/${horizon} ordres évaluables` : `Référence · ${ordersOf(before.orders)} avant l’analyse`}>
        <p className="text-muted-foreground">
          Sont exclus du calcul le travail de correction et les ordres à l’origine du constat ({trigger}).
          {' '}Jusqu’à {horizon} ordres évaluables de chaque côté, sur les projets et dépôts à l’origine du constat.
        </p>
        {mixed.length > 0 && <p>Réglages différents parmi les ordres comparés · {mixed.join(', ')}.</p>}
        <table className="w-full table-fixed text-left">
          <thead>
            <tr>
              <th className="w-5/12 font-medium">Indicateur</th>
              <th className="font-medium">Avant</th>
              {after && <th className="font-medium">Après</th>}
            </tr>
          </thead>
          <tbody>
            {rows.map((key) => (
              <tr key={key} className="border-t border-border align-top">
                <th scope="row" className="py-1 pr-1 font-normal">
                  {metrics[key]}
                  {guardrails.includes(key) && key !== metric && <span className="block text-xs text-muted-foreground">À préserver</span>}
                </th>
                <td className="py-1"><Reading metric={key} sample={before} /></td>
                {after && <td className="py-1"><Reading metric={key} sample={after} /></td>}
              </tr>
            ))}
          </tbody>
        </table>
        {[before, after].map((set, i) => set && (
          <div key={i}>
            <p className="m-0">{i ? 'Après' : 'Avant'} · {set.scanned} examinés, {set.unknown} sans mesure{set.truncated && ', fenêtre limitée'}.</p>
            <Totals sample={set} scanned={set.scanned} />
          </div>
        ))}
        <p className="text-muted-foreground">Les plages à 95 % décrivent l’incertitude. Les écarts ne prouvent pas que la modification en est la cause.</p>
      </Disclosure>
    </div>
  );
}

const results = { promising: 'Piste à vérifier', regressed: 'Régression', no_gain: 'Gain insuffisant', inconclusive: 'Résultat incertain' };
const dollars = (micros: number) => (micros / 1e6).toLocaleString('fr-FR', { style: 'currency', currency: 'USD', maximumFractionDigits: 4 });

function Results({ report, now }: { report: Replay; now: string }) {
  const { suggestion, reason, scores, trials } = report;
  return (
    <>
      <p>
        {report.at && `Essai ${dated('de', report.at, now)}. `}
        {reason && reasons[reason]}
        {suggestion && `Variante à vérifier dans le dépôt · ${suggestion}.`}
        {' '}Le choix du modèle reste inchangé.
      </p>
      <ul className="m-0 grid list-none gap-3 p-0">
        {scores.map((score, i) => (
          <li key={score.id} className="grid gap-0.5">
            <StatusLabel>
              {i === 0 ? 'Référence' : score.id}{score.id === suggestion && ' · suggérée'}
              {' '}· {score.passed}/{trials} {trials > 1 ? 'réussis' : 'réussi'} · {score.controls}/{trials} {trials > 1 ? 'contrôles' : 'contrôle'}
            </StatusLabel>
            {i > 0 && (
              <span>
                {score.wins} {score.wins > 1 ? 'échecs corrigés' : 'échec corrigé'} · {score.losses} {score.losses > 1 ? 'réussites perdues' : 'réussite perdue'}
              </span>
            )}
            <span className="text-muted-foreground">
              {score.model} demandé · {score.effective ? `${score.effective} observé` : 'modèle non confirmé'} · effort {score.effort}
              {' '}· consigne {score.prompt} · règles {score.rules.slice(0, 10)}
            </span>
            <span className="tabular-nums">
              {span(score.elapsedMs)} · {score.fresh == null ? 'jetons inconnus' : `${number(score.fresh)} jetons hors cache`}
              {' '}· {score.costMicros == null ? 'coût inconnu' : dollars(score.costMicros)}
            </span>
          </li>
        ))}
      </ul>
      <p className="text-xs/5 text-muted-foreground">
        Contrôles compris · suite {report.suite.slice(0, 12)} · {report.runner}
        {report.budgetCents != null && ` · budget ${dollars(report.budgetCents * 10000)}`}
      </p>
    </>
  );
}

export function Experiment({ one, now }: { one: Improvement; now: string }) {
  const report = one.learning?.report;
  const canRun = one.learning?.bound && one.metric && one.state !== 'dismissed';
  if (!report && !canRun) return null;
  return (
    <Disclosure summary={report ? `Essai synthétique · ${results[report.status]}` : 'Préparer un essai synthétique'}>
      {report && <Results report={report} now={now} />}
      {canRun && (
        <>
          <p>Dans le terminal propriétaire, exporte le cas puis suis le guide des essais d’Etabli. Seul un lancement avec configuration appelle les modèles.</p>
          <code className="block select-all wrap-anywhere">fleet order study --experiment {one.id} &gt; {one.id}.json</code>
          <p className="text-muted-foreground">L’essai reproduit le type d’incident avec des données fictives. L’export exclut la demande et les traces.</p>
        </>
      )}
    </Disclosure>
  );
}
