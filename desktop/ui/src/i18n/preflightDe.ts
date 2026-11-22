// Die Texte der Speicherprüfung beim Start auf Deutsch. Dieselben Schlüssel und Platzhalter wie
// `preflightEn.ts` (der Compiler und ein Test prüfen das). Die Vorlage ist das Mockup
// (`home-preflight`); die Wörter sind Vorschläge wie alle Texte der Fenster.
import type { Catalog } from './en';

export const preflightDe: Catalog['preflight'] = {
  title: {
    now: '{model} passt gerade nicht ganz',
    machine: '{model} passt nicht auf diesen PC',
    anyway: '{model} trotzdem starten?',
  },
  body: {
    estimate: 'Die Speicherprüfung vor dem Start hat gemessen: {model} braucht etwa {need} GPU-Speicher. Frei sind {free}.',
    weights: 'Die Speicherprüfung vor dem Start hat gemessen: Allein die Gewichte von {model} sind {need} groß. Frei sind {free} GPU-Speicher.',
    unknownFree: 'Die Speicherprüfung vor dem Start hat gemessen: {model} braucht etwa {need} GPU-Speicher.',
    machine:
      'Die Speicherprüfung hat gemessen: Allein die Gewichte von {model} sind {need} groß. Die Karte fasst {card}, der Arbeitsspeicher {ram}, zusammen {total}.',
    nothing: 'Die Speicherprüfung vor dem Start hat ergeben, dass {model} nicht passt.',
    kept: 'Nichts wurde gestoppt: Das Modell, das jetzt läuft, läuft weiter.',
    anyway:
      'Die Speicherprüfung sagt, dass es nicht passt. {model} kann mit „zu wenig Speicher“ abbrechen, oder andere Apps verlieren die Karte. Es wird keine Einstellung geändert.',
  },
  rail: {
    pool: 'GPU · {size}',
    short: 'zu wenig',
    other: 'Andere Apps',
    rest: 'Gedächtnis und Engine',
    over: 'Fehlt',
    summary: 'Andere Apps {other}, {model} {need}, davon {over} über der Grenze',
    summaryFits: 'Andere Apps {other}, {model} {need}',
    summaryUnknown: 'Die Größe der Karte ist nicht bekannt',
    unknown: 'Die Größe der Karte ist nicht bekannt, deshalb lässt sich der Speicher nicht zeichnen.',
  },
  ways: {
    label: 'Wie starten?',
    checking: 'Prüft, was passt',
    checkingBody: 'Berechnet, welcher Ausweg auf diesem PC funktioniert.',
    less: {
      title: 'Mit {context} statt {current} Gedächtnis starten',
      titleLocked: 'Mit weniger Gedächtnis starten',
      aside: 'Passt · {free} frei',
      body: '{model} vergisst früher, sonst ändert sich nichts. Später wieder erhöhbar.',
    },
    system: {
      title: 'Teil des Modells in den Arbeitsspeicher',
      aside: 'Langsamer',
      body: 'Die Engine legt, was nicht auf die Karte passt, in den Arbeitsspeicher. Das Modell antwortet langsamer; wie viel langsamer, hängt vom Modell ab.',
    },
    hook: {
      title: 'Erst {apps} bitten, Speicher freizugeben',
      titleLocked: 'Erst die App mit der GPU bitten, Speicher freizugeben',
      aside: 'Wartet bis {wait}',
      body: 'Ruft den eingerichteten Hook noch einmal auf. Lässt die App nicht los, bleibt das jetzt laufende Modell geladen.',
    },
    why: {
      raw: 'Das Gedächtnis legt das Rohargument {arg} fest. Auf der Seite des Modells ändern.',
      absent: 'Diese Engine hat keine solche Einstellung.',
      noneFits: 'Auch das kleinste Gedächtnis passt nicht in das, was jetzt frei ist.',
      noneFitsSystem: 'Auch mit dem Rest im Arbeitsspeicher würde es nicht passen.',
      lift: 'Das würde die Rohargumente des Modells umschreiben. Auf der Seite des Modells ändern, dort ist die Änderung am Befehl zu sehen.',
      noContext: 'Das Gedächtnis, mit dem dieses Modell startet, ist nicht bekannt.',
      tooBig: 'Allein die Gewichte sind größer als Karte und Arbeitsspeicher zusammen ({total}).',
      already: 'Dieses Modell lässt die Engine den Rest schon in den Arbeitsspeicher legen.',
      notInCatalog: 'Dieses Modell steht nicht im Katalog, seine Einstellungen lassen sich hier nicht speichern.',
      preview: 'Die Speicherprüfung konnte dieses Modell nicht vorab berechnen: {words}',
      previewNone: 'Die Speicherprüfung konnte dieses Modell nicht vorab berechnen.',
      noHook: 'Es ist kein Hook eingerichtet. In den Einstellungen unter „Hooks vor dem Start“ einen anlegen.',
      hooksSkip: 'Jeder eingerichtete Hook überspringt dieses Modell.',
    },
  },
  footer: {
    measured: 'Gemessen {time}',
    cancel: 'Abbrechen',
    anyway: 'Trotzdem starten',
    anywayHint: 'Kann mit „zu wenig Speicher“ abbrechen oder andere Apps von der Karte verdrängen',
    startLess: 'Mit {context} starten',
    startSystem: 'Auslagern und starten',
    startHook: 'Bitten und starten',
    start: 'Starten',
    back: 'Zurück',
    confirmAnyway: 'Ja, trotzdem starten',
  },
  busy: {
    saving: 'Die Einstellung wird gespeichert',
    starting: 'Wird gestartet',
  },
  error: {
    fallbackRunning: 'Das Ersatzmodell {model} läuft.',
    save: 'Die Einstellung ließ sich nicht speichern: {words}',
    saveNone: 'Die Einstellung ließ sich nicht speichern.',
    start: 'Der Start ist fehlgeschlagen: {words}',
    startNone: 'Der Start ist fehlgeschlagen.',
  },
  // Die Warnung eines Starts, der gelaufen ist: der eigene Satz des Hintergrunddiensts, als solcher
  // gekennzeichnet (PL1: einen Satz eines anderen Programms zeigt man, wie er geschrieben wurde).
  warning: 'Der Speichercheck sagt: {sentence}',
  // Dieselbe Warnung aus ihren Zahlen, in der Sprache des Fensters: der Satz nennt die Prüfung selbst.
  warningMeasured: '{sentence}',
};
