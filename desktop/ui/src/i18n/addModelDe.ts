// Die Texte des Fensters „Modell hinzufügen“ auf Deutsch: dieselben Schlüssel und Platzhalter wie
// `addModelEn.ts` (der Compiler und ein Test prüfen das).
import type { Catalog } from './en';

export const addModelDe: Catalog['addModel'] = {
  search: 'Modelle suchen',
  placeholder: 'Modellname, Besitzer/Repository oder Link',
  submit: 'Hugging Face durchsuchen',
  badLink: 'Dieser Link führt zu keinem Hugging-Face-Modell.',
  localPath: 'Das ist ein Pfad auf diesem PC. Die Datei stattdessen über „Datei wählen“ hinzufügen.',
  engine: 'Engine',
  allEngines: 'Alle nutzbaren Engines',
  fitsOnly: 'Nur was passt',
  local: 'Datei auf diesem PC',
  listed: { one: '{count} gelistetes Modell', other: '{count} gelistete Modelle' },
  noneListed: 'Kein gelistetes Modell für „{query}“.',
  noneFiltered: 'Kein gelistetes Modell passt zu diesen Filtern.',
  onlyBlocked: '„{query}“ ist nur für Engines gelistet, die hier nicht laufen. {engine} {reason}',
  hidden: {
    one: '{count} Modell wird nicht gezeigt, weil seine Engine auf diesem PC nicht läuft.',
    other: '{count} Modelle werden nicht gezeigt, weil ihre Engines auf diesem PC nicht laufen.',
  },
  showAll: 'Alle {count} zeigen',
  section: { ready: 'Sofort nutzbar', update: 'Engine-Update nötig', install: 'Engine noch nicht installiert' },
  recommended: 'Empfohlen',
  askHub: 'Auf Hugging Face nach „{query}“ suchen',
  addById: '{id} per ID für vLLM eintragen',
  back: 'Zurück zur Liste',
  edition: 'Ausgabe',
  original: 'Originalfassung',
  version: 'Version',
  engineState: { ready: 'Installiert', update: 'Update nötig', install: 'Noch nicht installiert' },
  allFiles: 'Alle Dateien in diesem Repository',
  openEngines: 'Engines öffnen',
  fit: { card: 'Passt auf die Grafikkarte', memory: 'Nutzt auch Arbeitsspeicher', none: 'Zu groß für diesen PC' },
  fitCheck: 'Nach der Dateigröße und dem Speicher dieses PCs beurteilt. Nach dem Hinzufügen beurteilt die Modellseite es mit seinem Kontext.',
  setupNote: 'Die Einrichtung zeigt vor dem Start, was geladen wird und wie das Modell auf diesem PC läuft.',
  referenceNote: 'vLLM lädt die Gewichte beim ersten Start selbst herunter.',
  existingNote: 'Diese Datei liegt für eine andere Engine schon auf diesem PC und wird nicht noch einmal geladen.',
  blocked: {
    gpu: 'läuft auf dieser Grafikkarte nicht.',
    driver: 'braucht einen neueren NVIDIA-Treiber.',
  },
};
