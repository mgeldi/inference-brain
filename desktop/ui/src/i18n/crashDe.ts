// The crash dialog's words, in German. See `crashEn.ts` for why they sit beside the dialog and not
// in `de.ts`. German addresses nobody anywhere (docs/development/copy.md rule 3): the cause of a
// crash is a fact, and the one next step is an infinitive.

import type { CrashWords } from './crashEn';

export const crashDe: CrashWords = {
  title: 'Der Absturz von {model}',
  titleNoModel: 'Der Absturz des Modells',
  reading: 'Der Absturzordner wird gelesen…',
  refused: 'Der Absturzordner ließ sich nicht lesen. Details stehen in den Logs.',
  lines: 'Die letzten Zeilen des Modells',
  noLines: 'Das Modell hat vor dem Ende keinen Fehler ausgegeben. Alles, was es geschrieben hat, steht in den Logs.',
  openFolder: 'Absturzordner öffnen',
  close: 'Schließen',
  cause: {
    mtp: 'Die Einstellungen verlangen Vorausschau (MTP), aber diese Modelldatei hat keinen MTP-Kopf. Eine Voreinstellung ohne MTP wählen.',
    oom: 'Der Grafikkarte ging der Speicher aus. Weniger Gedächtnis (Kontext) oder eine kleinere Voreinstellung wählen.',
    architecture: 'Dieser llama.cpp-Build kann diese Modelldatei nicht lesen. Ein neuerer Build kann es vielleicht.',
  },
  fix: {
    body: 'Ein Gedächtnis von {context} sollte in den freien Speicher passen. Es wird für dieses Modell gespeichert.',
    start: 'Mit {context} starten',
    failed: 'Das Modell wurde nicht gestartet.',
  },
};
