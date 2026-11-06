// Die Texte der Modellauswahl auf Deutsch. Dieselben Schlüssel und Platzhalter wie `modelPickerEn.ts`
// (der Compiler und ein Test prüfen das). Kein „du“ und kein „Sie“.
import type { Catalog } from './en';

export const modelPickerDe: Catalog['modelPicker'] = {
  placeholder: 'Nach Name, Quant, Gedächtnis (Kontext) oder Engine suchen',
  list: 'Modelle',
  readyToStart: 'Startbereit',
  readyHeading: 'Startbereit',
  notReadyHeading: 'Nicht bereit',
  showNotReady: 'Modelle zeigen, die nicht bereit sind ({count})',
  noMatch: 'Kein Modell passt zu „{query}“.',
  noMatchReady: 'Kein startbereites Modell passt zu „{query}“.',
  noneReady: 'Auf diesem PC ist kein Modell startbereit.',
  results: { one: '{count} Modell gelistet', other: '{count} Modelle gelistet' },
  clear: 'Suche leeren',
  loaded: 'Geladen',
  why: {
    file: 'Datei fehlt',
    engine: 'Engine fehlt',
    fit: 'Passt nicht',
    download: 'Lädt herunter',
    remote: 'Läuft woanders',
    archived: 'Archiviert',
  },
};
