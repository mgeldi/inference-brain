// Die deutschen Wörter der Rezepte: die getesteten Vorschläge der Modell-Übersicht, der Rezept-Block
// der Modellseite und die Zeilen, die jede Fläche mit Rezeptwerten teilt (woher die Werte kommen,
// was an diesen PC angepasst wurde, welchen Build sie brauchen). Sie müssen genau die Schlüssel und
// Platzhalter von `recipesEn.ts` haben (der Compiler und ein Test prüfen es).
//
// Was die Bibliothek über ein Rezept schreibt (seine Zusammenfassung, der Grund für einen Build) sind
// Daten und stehen so da, wie sie sind; alles drumherum ist Katalogtext. Die Werte eines Rezepts sind
// eine Messung auf einem Rechner und heißen immer so.
import type { Catalog } from './en';

export const recipesDe: Catalog['recipes'] = {
  kind: {
    measured: 'Gemessen, nicht garantiert',
    example: 'Ein Beispiel, nicht gemessen',
  },
  provenance: {
    label: 'Woher diese Werte kommen',
    method: 'Methode: {method}',
  },
  adjusted: {
    lead: 'An diesen PC angepasst.',
    onCards: 'Gemessen auf einer Karte mit {measured}; dieser PC hat eine Karte mit {here}.',
    onMeasured: 'Gemessen auf einer Karte mit {measured}.',
    changes: 'Geändert: {changes}.',
    memory: 'Gedächtnis {from} → {to}',
    parallel: 'parallele Anfragen {from} → {to}',
    system: 'ein Teil des Modells im Arbeitsspeicher',
    other: '{setting} {from} → {to}',
    nothing: 'Für diesen PC musste nichts geändert werden.',
    unknown: 'Nicht angepasst: Das Rezept oder dieser PC nennt die Größe der Grafikkarte nicht, deshalb sind es die Werte wie gemessen.',
  },
  hardware: {
    cards: { one: 'eine Grafikkarte mit {memory}', other: '{count} Grafikkarten mit je {memory}' },
    withMemory: '{cards} und {ram} Arbeitsspeicher',
  },
  needs: {
    build: 'Braucht den Build {build}',
    fallback: 'Upstream-Ersatz vorhanden',
    noFallback: 'Kein Upstream-Ersatz',
  },
  setting: {
    context: 'Gedächtnis',
    gpu_layers: 'Platzierung',
    parallel: 'Parallele Anfragen',
    batch: 'Batch-Größe',
    threads: 'Threads',
    kv_cache: 'Gedächtnis-Genauigkeit',
    reasoning_budget: 'Denkbudget',
    temperature: 'Temperatur',
    top_p: 'Top-p',
    top_k: 'Top-k',
    min_p: 'Min-p',
    other: 'Einstellung {key}',
  },
  value: {
    all: 'Alles auf der GPU',
    auto: 'Automatisch angepasst',
    layers: { one: '{count} Schicht auf der GPU', other: '{count} Schichten auf der GPU' },
    unset: 'Nicht gesetzt',
    tokens: '{count} Tokens',
  },
  suggestions: {
    title: 'Passend für diesen PC',
    lead: 'Getestete Vorschläge',
    browse: 'Alle Modelle durchsuchen',
    label: 'Getestete Vorschläge für diesen PC',
    model: 'Modell',
    format: 'Format',
    size: 'Größe',
    fit: 'Passform',
    action: 'Aktion',
    sizeUnknown: 'Größe nicht bekannt',
    here: 'Schon auf diesem PC',
    notHere: 'Nicht auf diesem PC',
    download: 'Herunterladen',
    downloadNamed: '{model} herunterladen',
    open: 'Öffnen',
    openNamed: '{model} und sein Rezept öffnen',
    loading: 'Die getesteten Vorschläge werden geladen',
    none: 'Noch keine getesteten Vorschläge verfügbar.',
    unavailable: 'Diese Version kann die getesteten Vorschläge noch nicht lesen. „Modell hinzufügen“ sucht und lädt weiterhin.',
    failed: 'Die getesteten Vorschläge ließen sich nicht lesen.',
  },
  block: {
    title: 'Rezept',
    lead: 'Getestete Einstellungen für dieses Modell',
    label: 'Rezept: {name}',
    setting: 'Einstellung',
    recipe: 'Rezept',
    now: 'Jetzt',
    use: 'Diese Einstellungen verwenden',
    useBusy: 'Wartet auf die Schätzung',
    staged: { one: '{count} Einstellung ist vorgemerkt. Schätzung prüfen, dann mit der Schaltfläche unten übernehmen.', other: '{count} Einstellungen sind vorgemerkt. Schätzung prüfen, dann mit der Schaltfläche unten übernehmen.' },
    nothing: 'Dieses Modell hat diese Einstellungen schon. Es gibt nichts zu übernehmen.',
    nothingStageable: 'Keine dieser Einstellungen lässt sich hier ändern, deshalb gibt es nichts zu übernehmen.',
    status: {
      same: 'Schon gesetzt',
      staged: 'Vorgemerkt',
      rawWhich: 'Ersetzt das Rohargument {arg}. Die Änderung wird vor dem Speichern gezeigt.',
      locked: 'Von der Engine gesperrt',
      absent: 'Diese Engine hat dafür keine Einstellung',
      unmapped: 'Keine typisierte Einstellung; die Rohargumente nutzen',
      build: 'Braucht den Build {build}',
    },
    upstream: {
      label: 'Stattdessen die Upstream-Werte verwenden',
      hint: 'Sie laufen auf dem Standard-Build, wurden aber nicht gemessen. Von der Messung weichen sie hier ab:',
      differs: '{setting}: {recipe} statt {measured}.',
      measured: 'Upstream-Wert; gemessen: {measured}',
    },
    needsLead: 'Braucht den Build {build}.',
    lowered: 'Für diesen PC gesenkt von {was}',
    otherEngine: 'Gemessen mit {measured}; dieses Modell läuft auf {engine}. Die Werte lassen sich nicht übertragen und werden hier nicht angewendet.',
    fallback: {
      none: 'Dieses Rezept braucht einen Build, der nicht zur Standard-Engine gehört, und nennt keine Werte für den Standard-Build.',
      engines: 'Engines öffnen',
    },
  },
};
