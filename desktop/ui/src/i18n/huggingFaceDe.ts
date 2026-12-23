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
    body: 'Wenn du suchst, ein Modell aus der Liste auswählst oder einen Download startest. Gesendet werden die Suchworte, die gewählte Datei und, falls gespeichert, das Token.',
  },
  search: {
    releases: 'Modelle nach Engine-Version',
    needRelease: 'Installiere oder aktualisiere {engine} unter Engines, um dieses Modell hinzuzufügen.',
    label: 'Bei Hugging Face suchen',
    hint: 'Suche nach dem Modellnamen oder gib Besitzer/Repository ein.',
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
  addExistingFile: 'Vorhandene Datei hinzufügen',
  catalogUnavailable: 'Die Katalogdatei ist nicht verfügbar: {file}',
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
    folderLikely: 'Passt voraussichtlich auf diesen PC',
    folderUnlikely: 'Passt voraussichtlich nicht auf diesen PC',
    folderEstimated: 'Berechnet aus den Dateigrößen des Ordners nach der Regel der Speicherprüfung beim Start, mit dem eigenen Speicherbedarf der Engine, wie er für das mitgelieferte Modell gemessen wurde (Kontext 131.072 Token). Auf diesem PC nicht gemessen.',
  },
  // Ein Repository, das ein veröffentlichter Modellordner ist (Edge0) und kein Satz von Quants: Es hat
  // keine Datei zum Wählen, die Liste sagt also, was es ist und wie groß es ist, und die geöffnete
  // Seite, was ihr einziger Knopf tut (den Ordner herunterladen, jede Datei prüfen, die Engine einrichten,
  // das Modell hinzufügen und starten), was ihn sperrt und wie ein Lauf endete, der nicht durchging.
  folder: {
    tag: '{engine}-Ordner',
    title: 'Modellordner',
    size: { one: '{size} in {count} Datei', other: '{size} in {count} Dateien' },
    source: 'Von huggingface.co/{repo}.',
    here: '{size} davon liegen schon im Modellordner und werden nicht erneut heruntergeladen.',
    checked: 'Jede Datei wird gegen die Angaben von Hugging Face geprüft (Commit {commit}).',
    engineHere: '{engine} ist installiert.',
    // Wo die Engine nicht installiert ist: gesagt nach der Art, wie ihr Installationsplan sie hierher bringt (Bau aus festem Quelltext, Download oder noch nicht bekannt).
    engineBuild: '{engine} ist noch nicht installiert und wird zuerst eingerichtet (unter Linux aus dem Quelltext gebaut, einige Minuten).',
    engineDownload: '{engine} ist noch nicht installiert und wird zuerst eingerichtet ({size} werden heruntergeladen).',
    engineMissing: '{engine} ist noch nicht installiert und wird zuerst eingerichtet.',
    what: 'Lädt die {files} Dateien des Ordners in Ihren Modellordner, prüft jede einzelne, richtet die Engine {engine} ein, falls sie fehlt, fügt das Modell hinzu und startet es.',
    button: 'Herunterladen und einrichten ({size})',
    buttonHere: 'Einrichten',
    plan: 'Dateiliste des Ordners wird gelesen …',
    // Was den Knopf sperrt, in den Worten der Seite; die des Plans (eine Absage nach dem Druck) stehen unter `refused`.
    block: {
      noCommit: 'Hugging Face nennt für dieses Repository keinen Commit, daher lassen sich die Dateien nicht prüfen.',
      incomplete: 'Im Ordner fehlt {file}; {engine} braucht diese Datei.',
      unknown: 'Dieser Ordner lässt sich von hier aus nicht einrichten.',
      unsupported: '{engine} läuft auf diesem PC nicht, daher lässt sich dieser Ordner hier nicht einrichten.',
      busy: 'Eine andere Einrichtung läuft. Diese kann starten, wenn sie fertig ist.',
      unavailable: 'Diese Version der App kann keinen Modellordner einrichten.',
    },
    refused: {
      title: 'Der Ordner wurde nicht eingerichtet',
      revisionMoved: 'Das Repository hat sich auf Hugging Face geändert, seit es aufgelistet wurde. Suchen Sie erneut und starten Sie den Download dann noch einmal.',
      modelUnknown: '{engine} kann in der Version, die diese App einrichtet, dieses Modell nicht ausführen ({name}). Es wurde nichts heruntergeladen.',
      unverifiable: '{file} lässt sich nicht prüfen: Hugging Face veröffentlicht dafür keine SHA-256-Prüfsumme. Es wurde nichts heruntergeladen.',
      mismatch: '{file} ist nicht so angekommen, wie Hugging Face die Datei auflistet. Es wurde nichts geschrieben. Ursache kann ein beschädigter Download oder eine geänderte Datei sein; versuchen Sie es später erneut.',
      unsafeName: '{name} lässt sich nicht schreiben: Der Name ist keiner, den diese App als Datei schreiben kann, oder eine andere Datei des Ordners heißt gleich, nur in anderer Groß- und Kleinschreibung. Es wurde nichts heruntergeladen.',
      pathTooLong: 'Eine Datei des Ordners hätte einen Pfad von {chars} Zeichen, und Windows öffnet höchstens {limit}. Legen Sie den Modellordner weiter oben im Dateisystem ab und starten Sie dann erneut. Es wurde nichts heruntergeladen.',
      noRoom: 'Nicht genug Speicherplatz: {need} sind noch herunterzuladen, {free} sind frei.',
    },
    notStarted: { title: 'Das Modell wurde hinzugefügt, aber nicht gestartet' },
    run: {
      cancelNote: 'Beim Abbrechen wird die Datei gelöscht, die gerade heruntergeladen wird. Fertige Dateien bleiben im Modellordner, und ein neuer Start macht von dort aus weiter.',
    },
    // Was ein Abbruch hinterlässt, je nachdem, wo die Einrichtung stand: noch nichts geholt (der Plan), der Engine-Schritt, eine Datei im Transfer (nur sie wird gelöscht) oder ein anderer Moment beim Modell.
    cancelled: {
      title: 'Einrichtung abgebrochen',
      plan: 'Es wurde nichts heruntergeladen.',
      engine: 'Der Engine-Schritt wurde abgebrochen, bevor eine Modelldatei heruntergeladen wurde.',
      body: 'Die Datei, die gerade heruntergeladen wurde, wurde gelöscht. Fertige Dateien bleiben im Modellordner, und ein neuer Start macht von dort aus weiter.',
      model: 'Fertige Dateien bleiben im Modellordner, und ein neuer Start macht von dort aus weiter.',
    },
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
    changedBuild: 'Der Herausgeber hat die Modelldateien geändert. Die Kompatibilität dieser Revision muss noch geprüft werden.',
    noChecksum: 'Hugging Face veröffentlicht für diese Datei keine Prüfsumme, sie ließe sich also nicht prüfen und wird nicht heruntergeladen.',
    strataQwen4Pack: 'Wähle Qwen4 im Strata-Engine-Katalog. Dort lädt die App das Paket zusammen mit Nachschlagetabelle, Tokenizer und Entwurfsmodell herunter.',
    strataInklingFile: 'Diese Strata-Komponente unterstützt die veröffentlichten Dateien für Inkling 2 Mini in SQ-10, SQ-15, SQv2-20, GSQ-RCO IQ3_S und Unsloth UD-Q4_K_XL.',
    strataOther: 'Strata unterstützt Qwen4-35B-A3B, Muse 1.5 Glimmer, Inkling 2 Mini und Qwen3.8-Flash-Next-Modelle; laut Hugging Face ist dies ein anderes Modell ({architecture}). Es wird nicht heruntergeladen: mit llama.cpp als Engine lässt es sich laden.',
    strataOwnPath: 'Strata führt Qwen3.6-35B-A3B ({architecture}) nur über seine eigene Einrichtung aus, die Inference Brain noch nicht anbietet. Es wird nicht heruntergeladen: mit llama.cpp als Engine lässt es sich laden.',
  },
  download: {
    what: 'Verbindet mit huggingface.co. Wird hinzugefügt, sobald die Prüfsumme stimmt.',
    basaltVersion: 'Im Katalog als kompatibel mit Basalt ab {version} geführt.',
    matchedBuild: 'Alle veröffentlichten Prüfsummen der Gewichte stimmen mit der für diese Engine geprüften Community-Version überein.',
    strataInklingSetup: 'Beim ersten Hinzufügen lädt die verwaltete Strata-Installation zusätzlich die Inkling-Engine für Textchat (444–663 MB) und Tokenizer-Daten (26 MB).',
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
