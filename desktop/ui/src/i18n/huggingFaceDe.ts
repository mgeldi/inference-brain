// Die Texte der Hugging-Face-Suche und des Downloads auf Deutsch. Dieselben Schlüssel und
// Platzhalter wie `huggingFaceEn.ts` (der Compiler und ein Test prüfen das). Die Sätze der
// Bibliothek (warum eine Version gewählt wurde, was der Hub geantwortet hat) stehen hier nicht:
// es sind ihre eigenen Worte, sie werden unverändert gezeigt.
import type { Catalog } from './en';

export const hfDe: Catalog['hf'] = {
  tab: {
    label: 'Woher das Modell kommt',
    pc: 'Auf diesem PC',
    hub: 'Hugging Face',
  },
  panel: { label: 'Hugging Face' },
  notice: {
    lead: 'Das verbindet mit huggingface.co.',
    body: 'Nur, wenn Suchen oder Herunterladen gedrückt wird. Gesendet werden die Suchworte, die gewählte Datei und, falls gespeichert, das Token.',
  },
  search: {
    label: 'Bei Hugging Face suchen',
    hint: 'Eingabetaste oder Knopf drücken. Nur Repositories mit GGUF-Dateien werden gelistet.',
    placeholder: 'Name eines Modells oder eines Autors',
    submit: 'Suchen',
    cancel: 'Suche abbrechen',
    needQuery: 'Ein Suchwort eingeben.',
  },
  token: {
    toggle: 'Hugging-Face-Token (optional)',
    label: 'Token',
    hint: 'Nur Modelle, die danach fragen (geschützte), brauchen eines. Es geht direkt in den Schlüsselbund des Systems und wird nicht wieder angezeigt. Entfernen geht unter Einstellungen, Zugangsdaten.',
    placeholder: 'Token einfügen',
    save: 'Token speichern',
    saved: 'Im Schlüsselbund des Systems gespeichert. Es wird nicht wieder angezeigt.',
    empty: 'Zuerst das Token einfügen.',
    failed: 'Das Token wurde nicht gespeichert: {words}',
    failedNone: 'Das Token wurde nicht gespeichert. Details stehen in den Logs.',
  },
  searching: 'Hugging Face wird durchsucht',
  cancelled: 'Die Suche wurde abgebrochen.',
  idle: {
    title: 'Noch nichts gesucht',
    body: 'Die Treffer erscheinen hier, jeder mit der Version, die zu diesem PC passt.',
  },
  none: {
    title: 'Nichts gefunden für „{query}“',
    body: 'Weniger oder andere Worte versuchen.',
  },
  failed: {
    none: 'Die Suche ist fehlgeschlagen. Details stehen in den Logs.',
    words: 'Die Suche ist fehlgeschlagen: {words}',
    retry: 'Erneut versuchen',
  },
  results: {
    label: 'Suchergebnisse',
    count: {
      one: '{count} Repository für „{query}“, die meistgeladenen zuerst',
      other: '{count} Repositories für „{query}“, die meistgeladenen zuerst',
    },
  },
  legend: { scale: 'Alle Balken im selben Maßstab, 0 bis {max} GB' },
  count: {
    download: '{shown} Download',
    downloads: '{shown} Downloads',
    like: '{shown} Like',
    likes: '{shown} Likes',
  },
  fit: {
    gpu: 'Datei passt auf die Grafikkarte',
    system: 'Datei größer als die Grafikkarte',
    check: 'Nur die Größe der Datei gegen den Speicher der Grafikkarte. Ist das Modell hinzugefügt, bewertet die Seite „Modelle“ es mit seinem Kontext und mit dem, was gerade läuft.',
    none: 'Zu groß für diesen PC',
    unknown: 'Passform unbekannt',
    unread: 'Dateien nicht lesbar',
    unsupported: 'Kein Chatmodell · wird nicht unterstützt',
    folderYes: 'Ordner passt auf diesen PC',
    folderCheck: 'Der Speicherbedarf, den der Einrichtungseintrag für diesen Ordner angibt, gegen die Grafikkarte und den Arbeitsspeicher dieses PCs. Mit dieser Prüfung bietet die Einrichtung den Eintrag an.',
  },
  // Ein Repository, das ein veröffentlichter Modellordner ist (Edge0) und kein Satz von Quants: Es hat
  // keine Datei zum Wählen, die Liste sagt also, was es ist und wie groß es ist, und die geöffnete
  // Seite, wie es hinzugefügt wird.
  folder: {
    tag: '{engine}-Ordner',
    title: 'Modellordner',
    size: { one: '{size} in {count} Datei', other: '{size} in {count} Dateien' },
    withSetup: 'Das ist ein Modellordner für die Engine {engine}, keine Modelldatei, deshalb wird hier nichts heruntergeladen: bei „{label}“ unter Modelle, Passend für diesen PC, „Einrichten“ drücken oder, wenn der Ordner schon auf diesem PC liegt, mit „Modell hinzufügen“, dann „Auf diesem PC“ hinzufügen.',
    noSetup: 'Das ist ein Modellordner für die Engine {engine}, keine Modelldatei, deshalb wird hier nichts heruntergeladen: Liegt der Ordner schon auf diesem PC, wird er mit „Modell hinzufügen“, dann „Auf diesem PC“ hinzugefügt.',
  },
  bar: {
    none: 'Keine Version zum Vergleichen',
    chosen: '{quant} ({size}) ist für diesen PC gewählt',
    smallest: 'Die kleinste Version, {quant} ({size}), passt nicht auf diesen PC',
    spill: 'Die kleinste Version, {quant} ({size}), ist größer als die Grafikkarte; den Rest nimmt der Arbeitsspeicher',
  },
  row: { note: 'Die Dateien waren nicht lesbar: {words}' },
  licence: {
    title: 'Lizenz',
    none: 'Keine Lizenz',
    tip: 'Die Lizenz, die der Autor auf der Modellseite nennt',
    tipNamed: 'Die Lizenz, die der Autor auf der Modellseite nennt: {licence}',
    missing:
      'Auf der Modellseite ist keine Lizenz vermerkt, deshalb lädt diese App es nicht herunter. Den Autor bitten, eine zu nennen, oder ein anderes Modell wählen.',
    body: 'Das ist die Lizenz, die der Autor auf der Modellseite nennt. Sie legt fest, was mit dem Modell erlaubt ist; vor der Nutzung dort nachlesen.',
  },
  gated: {
    tag: 'Geschützt',
    tip: 'Der Autor verlangt ein freigegebenes Hugging-Face-Konto',
    body: 'Dieses Modell ist geschützt: Hugging Face liefert es nur an ein Konto, das der Autor freigegeben hat. Ein Token dieses Kontos speichern, dann herunterladen.',
    addToken: 'Token hinzufügen',
  },
  detail: { back: 'Zurück zu den Treffern' },
  files: {
    title: 'Version (Quant)',
    label: 'Versionen dieses Modells',
    none: 'Dieses Repository hat keine vollständige Modelldatei zum Herunterladen.',
    chosen: 'Nach Dateigröße gewählt',
    fitsNow: 'Kleinere Version für aktuell freien VRAM',
    here: 'Schon auf diesem PC',
    parts: { one: '{size} in {count} Teil', other: '{size} in {count} Teilen' },
    aside: {
      one: '{count} weitere gelistete Datei ist kein vollständiges Modell (ein Teil eines unvollständigen Satzes, ein Projektor oder eine Wichtigkeitsmatrix) und bleibt weg.',
      other: '{count} weitere gelistete Dateien sind keine vollständigen Modelle (Teile unvollständiger Sätze, Projektoren oder Wichtigkeitsmatrizen) und bleiben weg.',
    },
  },
  reason: {
    title: 'Warum diese',
    none: 'Warum keine gewählt ist',
    capacity: '{device} hat insgesamt {total}. Die Prüfung hält {reserve} für Engine und Cache frei.',
    systemMemory: 'Der Arbeitsspeicher',
    free: 'Aktuell sind {size} VRAM frei.',
    estimated: 'Verglichen wird nur die Dateigröße: Die Datei ist kleiner als dieser Speicher. Wie gut das Modell läuft, hängt von Engine und Einstellungen ab.',
    noFit: 'Verglichen wird nur die Dateigröße: Keine Version hat eine Datei, die kleiner als dieser Speicher ist. Ein Start, der einen Teil des Modells im Arbeitsspeicher hält, kann eine größere trotzdem ausführen, langsamer.',
  },
  large: {
    warning: 'Die Datei dieser Version ist größer als der Speicher, mit dem sie oben verglichen wird. Sie läuft nur mit einem Teil im Arbeitsspeicher, langsamer, oder gar nicht.',
    confirm: 'Trotzdem herunterladen',
  },
  block: {
    noEngine: 'Es ist noch keine Engine eingerichtet, eine geladene Datei ließe sich also nicht hinzufügen. Zuerst unter Engines eine einrichten.',
    noLicence: 'Auf der Modellseite ist keine Lizenz vermerkt, deshalb wird es nicht heruntergeladen.',
    noChecksum: 'Hugging Face veröffentlicht für diese Datei keine Prüfsumme, sie ließe sich also nicht prüfen und wird nicht heruntergeladen.',
    strataOther: 'Strata führt nur Qwen3.8-Flash-Next-Modelle aus (Swift 1.5, Coder, Unsloth-Dateien); laut Hugging Face ist dies ein anderes Modell ({architecture}). Es wird nicht heruntergeladen: mit llama.cpp als Engine lässt es sich laden.',
    strataOwnPath: 'Strata führt Qwen3.6-35B-A3B ({architecture}) nur über seine eigene Einrichtung aus, die Inference Brain noch nicht anbietet. Es wird nicht heruntergeladen: mit llama.cpp als Engine lässt es sich laden.',
  },
  download: {
    what: 'Verbindet mit huggingface.co. Wird hinzugefügt, sobald die Prüfsumme stimmt.',
    strataUnknown: 'Hugging Face nennt für dieses Modell keine Architektur. Ob Strata es ausführen kann, zeigt erst die geladene Datei; sonst wird sie nicht hinzugefügt und lässt sich mit llama.cpp nutzen.',
    button: 'Herunterladen',
    buttonSize: '{size} herunterladen',
    chooseFirst: 'Zuerst eine Version wählen.',
    notStarted: 'Der Download hat nicht begonnen: {words}',
    notStartedNone: 'Der Download hat nicht begonnen. Details stehen in den Logs.',
  },
  run: {
    label: 'Fortschritt des Downloads',
    amount: '{done} von {total}',
    cancel: 'Download abbrechen',
    cancelling: 'Wird abgebrochen',
    starting: 'Der Download beginnt',
    unreadable: 'Der Download ist zu Ende, aber das Ergebnis war nicht lesbar. Im Modellordner nachsehen.',
    stage: {
      starting: 'Beginnt',
      downloading: 'Wird heruntergeladen',
      verifying: 'Datei wird geprüft',
      publishing: 'Wird in den Modellordner geschrieben',
    },
    hint: {
      starting: 'Bei Hugging Face wird die Dateiliste abgefragt; Lizenz und freier Speicherplatz werden geprüft.',
      downloading: 'Der Download läuft weiter, wenn dieser Bereich geschlossen wird. Beim Abbrechen wird die Teildatei gelöscht.',
      verifying: 'Die ganze Datei wird einmal gelesen und mit der SHA-256 verglichen, die Hugging Face veröffentlicht. Eine große Datei braucht eine Minute.',
      publishing: 'Die Prüfsumme stimmt. Die Datei wird an ihren Platz verschoben.',
    },
  },
  done: {
    title: 'Heruntergeladen und geprüft',
    checked: 'Die Datei passt zur Prüfsumme, die Hugging Face veröffentlicht ({digest}…). {size}, im Modellordner:',
    close: 'Fertig',
    another: 'Zurück zu den Treffern',
    visionOn: 'Liest Bilder: Der Bildleser wurde mitgeladen.',
    visionOff: 'Bilder sind aus: Der Bildleser passt nicht ohne Weiteres. „Bilder verstehen“ auf der Modellseite schaltet sie ein.',
    visionFailed: 'Der Bildleser ließ sich nicht laden. Das Modell läuft ohne ihn; „Bilder verstehen“ auf seiner Seite versucht es erneut.',
  },
  add: {
    adding: 'Wird zu den Modellen hinzugefügt',
    done: '{name} ist zu den Modellen hinzugefügt.',
    failed: 'Die Datei liegt im Modellordner, wurde aber nicht zu den Modellen hinzugefügt: {words}',
    failedNone: 'Die Datei liegt im Modellordner, wurde aber nicht zu den Modellen hinzugefügt. Details stehen in den Logs.',
    retry: 'Noch einmal hinzufügen',
  },
  // Ein Download, der endet, während kein Panel ihn verfolgt, mit der Datei im Modellordner und ohne
  // Eintrag dafür: wird einmal als Benachrichtigung vom Kern gesagt (`Notice::DownloadNotAdded`).
  // Die Worte der Bibliothek können den Pfad des Katalogs enthalten und bleiben im Panel und im
  // Protokoll des Auftrags.
  unadded: {
    title: 'Ein heruntergeladenes Modell wurde nicht hinzugefügt',
    body: '{file} liegt im Modellordner, steht aber nicht in der Modellliste. Zum Hinzufügen: „Modell hinzufügen“, dann „Auf diesem PC“.',
  },
  end: {
    cancelled: {
      title: 'Download abgebrochen',
      body: 'Die Teildatei wurde gelöscht. Im Modellordner wurde nichts geschrieben.',
    },
    checksum: {
      title: 'Die Prüfsumme stimmt nicht',
      body: 'Die Datei wurde gelöscht. Im Modellordner wurde nichts geschrieben. Ein beschädigter Download oder eine Datei, die sich bei Hugging Face geändert hat, kann die Ursache sein; später noch einmal versuchen.',
    },
    placing: {
      title: 'Die Datei ist geprüft, konnte aber nicht abgelegt werden',
      body: 'Die Prüfsumme stimmt. Die Datei wurde nicht in den Modellordner verschoben; die Details sagen, wo sie liegt.',
    },
    transfer: {
      title: 'Der Download ist stehen geblieben',
      body: 'Die Datei liegt nicht im Modellordner. Eine Teildatei kann bleiben, damit ein neuer Download dort weitermacht, wo dieser aufgehört hat.',
    },
    refused: {
      title: 'Der Download hat nicht begonnen',
      body: 'Es wurde nichts heruntergeladen.',
    },
    here: {
      title: 'Diese Datei liegt schon im Modellordner',
      body: 'Es wurde nichts heruntergeladen und nichts überschrieben. Die Datei kann so, wie sie ist, zu den Modellen hinzugefügt werden.',
      add: 'Diese Datei hinzufügen',
    },
    words: 'Details: {words}',
    back: 'Zurück',
  },
  wizard: {
    title: 'Ein Modell von Hugging Face holen',
    body: 'Ein Modell suchen, sehen, welche Version zu diesem PC passt, und es mit geprüfter Prüfsumme herunterladen. Das verbindet mit huggingface.co.',
    open: 'Bei Hugging Face suchen',
    close: 'Suche schließen',
    get: 'Bei Hugging Face finden',
    getNamed: 'Bei Hugging Face finden: {model}',
    noEngine: 'Zuerst eine Engine einrichten.',
  },
};
