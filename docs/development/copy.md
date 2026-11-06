# Copy guide

How the desktop app words things, in English and German. The words live in the catalogs under
`desktop/ui/src/i18n/` (`en.ts`, `de.ts` and one pair of files per screen); components hold no
user-facing text ([design system, Copy Layer](design-system.md#copy-layer)). Both languages have
equal rank: each is written as a native speaker would write it, not translated word for word.

The rules below apply to the Simple view: Start, Models, the model page without Expert, Setup,
Roles, Activity and the Simple sections of Settings. Expert, Engines and the log keep their
technical words (`KV cache precision`, `--ctx-size`, `upstream`), but rules 3 to 6 hold there too.

## Rules

**1. The everyday word comes first; the term follows in parentheses or in a tooltip.**

| English | German |
| --- | --- |
| Memory · 200K tokens (context) | Gedächtnis · 200K Tokens (Kontext) |
| Answer speed (decoding) | Antworttempo (Dekodierung) |
| Understand images (Vision) | Bilder verstehen (Vision) |
| Thinking (Reasoning) | Nachdenken (Reasoning) |
| The background service (daemon) is not answering | Der Hintergrunddienst (Daemon) antwortet nicht |

The term appears once, where the reader first meets the thing; after that the everyday word
stands alone.

**2. Keep it short.** Where two words say it, a sentence is too long. A status line is a row of
fragments joined by a middle dot. The state's icon already says "good" or "failed", so the text
does not repeat it with a ✓ or ✗ of its own.

| English | German |
| --- | --- |
| Ready · Qwen 3.6 · GPU | Bereit · Qwen 3.6 · GPU |
| Fits · 28.1 / 32 GB GPU · 3.9 GB free | Passt · 28,1 / 32 GB GPU · 3,9 GB frei |
| Memory 128K → 200K · restart about 35 s · memory is saved first | Gedächtnis 128K → 200K · Neustart etwa 35 s · Gedächtnis wird vorher gesichert |
| Quality · Balanced · Speed | Qualität · Ausgewogen · Tempo |
| Address · Model · Key | Adresse · Modell · Schlüssel |
| Chat · Report · Book | Chat · Bericht · Buch |

**3. A status line addresses nobody.** A state name, a fact beside it, a verdict, an event in a
list, a toast title and a step of a progress list say what is. They never contain "you", "du" or
"Sie". German addresses nobody anywhere in the app: an instruction is an infinitive ("Datei
wählen", "Den Text markieren und von Hand kopieren."), and a status line starts with its noun,
not with a pronoun. English may say "you" in an explanation ("Models you add appear here"), never
in a status line.

| Not this | This |
| --- | --- |
| Writing to your models folder | Writing to the models folder |
| Ändern Sie es unten bei den Rohargumenten. | Unten bei den Rohargumenten ändern. |
| Ich finde heraus, welcher Weg trägt. | Berechnet, welcher Ausweg funktioniert. |

The test `no_simple_string_uses_second_person_in_a_status_line` in
`desktop/ui/src/i18n/copy.test.ts` checks the status-line keys of the Simple view in both
catalogs. A new status line goes into its key list.

**4. An error says what happened, then the one next step.** It does not blame the reader, does
not show an error code as the message, and does not name a cause the app cannot know.

| English | German |
| --- | --- |
| An error occurred. Details are in the logs. | Ein Fehler ist aufgetreten. Details stehen in den Logs. |
| The test failed. Details are in the logs. | Der Test ist fehlgeschlagen. Details stehen in den Logs. |
| Does not fit on the GPU. Lower the memory or move parts to system memory. | Passt nicht auf die GPU. Gedächtnis senken oder Teile in den Arbeitsspeicher legen. |
| No hook is set up. Add one in Settings, under Hooks before start. | Es ist kein Hook eingerichtet. In den Einstellungen unter „Hooks vor dem Start“ einen anlegen. |

When the failing operation has no name, the sentence is "An error occurred." / "Ein Fehler ist
aufgetreten." When it has one, the operation fails: "Copying failed.", "The search failed." / "Der
Test ist fehlgeschlagen.", "ließ sich nicht speichern". The pointer after it is always "Details are
in the logs." / "Details stehen in den Logs." Not "That did not work", "did not go through", "Das ist
fehlgeschlagen", "hat nicht geklappt" or "Einzelheiten stehen im Protokollordner".

**5. Buttons name their action.** Verb and object when the object is not obvious ("Take GPU back",
"GPU zurückholen"). A confirmation repeats the action on its button ("Clear role", "Rolle
entfernen"), never "OK" or "Yes" alone.

**6. Numbers come from `Intl`, never from a string.** `desktop/ui/src/i18n/format.ts` formats
numbers, sizes, durations and times in the UI locale: the German decimal comma (`27,4 GB`), a
no-break space before every unit, sizes counted in 1024s, `K` for thousands of tokens (`200K`).
A catalog value holds a `{placeholder}` for each number.

## Words

One word per thing, in every screen.

| English | German | Not |
| --- | --- | --- |
| memory (the context) | Gedächtnis (Kontext) | context, Kontextfenster |
| system memory | Arbeitsspeicher | RAM, Systemspeicher |
| GPU memory | GPU-Speicher | VRAM |
| background service | Hintergrunddienst | daemon, Dienst (in the Simple view) |
| engine | Engine | backend |
| save memory, restore memory | Gedächtnis sichern, zurückholen | wiederherstellen |
| GPU lease, lent, take back | GPU-Ausleihe, verliehen, zurückholen | |
| the borrowing app | die leihende App | lender |
| sleep, wake | schlafen, aufwecken | |
| stop (a model, the service) | stoppen | beenden, anhalten |
| quit (the app) | beenden | |
| try again | Erneut versuchen | Noch einmal versuchen |
| logs, Open logs | Logs, Logs öffnen | log folder, Protokoll, Protokollordner |
| details | Details | Einzelheiten |
| approval sidecar | der Freigabe-Sidecar | |
| images (vision) | Bilder (Vision) | |

## Length

German runs about 30 % longer than English. Nothing may rely on a fixed width. Every screen is
checked at 800 × 520 and in the pseudo-locale `xx`, which makes each English value at least 40 %
longer and brackets it, so that a clipped string shows. The overflow specs under
`desktop/ui/e2e/` run both.

## Catalog mechanics

- Keys are stable and grouped by where the words appear. A copy change rewrites values, never keys.
- `de.ts` has exactly the keys of `en.ts`, and every value the same `{placeholders}`
  (`desktop/ui/src/i18n/i18n.test.ts`). A plural is `{ one, other }`.
- A sentence another program writes (the background service's reason, a library's summary) is
  shown as it stands and is not copy. Where the app maps a code to its own words, the English
  value stays identical to the service's sentence.
- A reason the window shows is a **code**, never a sentence the window read. The wire carries the
  code with the names its words fill (`lift::LiftError::refusal`, `PreflightIssue::code`,
  `job.error_code`), and the catalog words it in both languages: `lift.*`,
  `settings.diagnostics.check.reason.*`, `engines.fault.*`. A code this build has no words for,
  and a report that carries only free text, is shown verbatim behind a short muted lead that names
  who wrote it (`lift.lead`, `settings.diagnostics.check.said`): "Engine says:" /
  "Meldung der Engine:", "The check says:" / "Meldung der Prüfung:". Nothing matches an English
  sentence and translates it: a reason is only ever a code.
- Every key has German words of its own. A German value that repeats the English one is a bug
  unless the text carries no language of its own — a unit, an acronym, a number, a path, code, a
  placeholder, a product name, or the technical vocabulary of Expert, Engines and the log.
  `no_german_value_repeats_an_english_sentence` in `desktop/ui/src/i18n/copy.test.ts` checks it,
  with the shared words listed there.
