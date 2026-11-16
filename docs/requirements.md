# Inference Brain Anforderungen

Stand: 12. Oktober 2026. Status: Verbindliche Anforderungsbasis; GUI, Installer und Windows-Port werden umgesetzt.

Inference Brain soll eine lokale Anwendung zum Einrichten, Konfigurieren und
Betreiben von LLMs über mehrere Inferenzbackends werden. Nutzer sollen die
unterstützten Abläufe vollständig über eine GUI erledigen können. Linux und
Windows gehören zum verbindlichen Produktumfang. Vorhandene Backends,
Modellgewichte und Einstellungen sollen weiterverwendet werden können.

Diese Anforderungen beschreiben das Zielprodukt. Die nachfolgend als vorhanden
aufgeführten Funktionen sind keine Aussage, dass der gesamte Produktumfang
bereits implementiert oder auf beiden Plattformen qualifiziert ist.

## 1 Verbindlichkeit und Nachverfolgung

| Kennzeichnung | Bedeutung |
| --- | --- |
| **V** | Verbindlich: ausdrücklich vom Nutzer verlangt oder bereits als bestehender Produktumfang zu erhalten |
| **A** | Abgeleitete Anforderung: erforderlich, damit die verbindlichen Nutzerabläufe zuverlässig funktionieren |
| **E** | Empfehlung: vorgeschlagene Erweiterung oder technische Richtung; noch keine verbindlich gewählte Lösung |
| **O** | Offene Entscheidung: vor der betroffenen Umsetzung oder Freigabe zu klären |

Kennzeichnungen gelten jeweils für die einzelne Anforderung. Empfohlene
Reihenfolgen, zusätzliche Adapter und technische Lösungsvarianten werden nicht
allein durch ihre Erwähnung zu verbindlichen Produktentscheidungen.

Jede Anforderung hat eine dauerhafte ID. Umsetzung, Tests, Dokumentation und
offene Befunde sollen auf diese IDs verweisen. IDs werden bei Änderungen nicht
neu vergeben. Der Status einer Anforderung wird mit nachvollziehbarer Evidenz
geführt, beispielsweise offen, in Umsetzung, implementiert, geprüft oder
blockiert. Eine Aussage wie „geprüft“ nennt Plattform, Backendversion und Art
der Prüfung.

Die wesentlichen ausdrücklichen Vorgaben sind:

- **V:** Ein lokales Inference Brain für LLMs mit Unterstützung mehrerer Backends.
- **V:** Die bereits vorhandenen Backend-Adapter bleiben erhalten.
- **V:** Ein GUI-Einrichtungsassistent soll Backends automatisch installieren können.
- **V:** Nutzer sollen Einrichtung und Konfiguration vollständig per GUI erledigen können.
- **V:** Mindestens Windows-Support zusätzlich zum bestehenden Linux-Unterbau.
- **V:** Die Umsetzung und die Dokumentation sollen langfristig verbessert werden.
- **V:** Produktcode und öffentliche Dokumentation bleiben von privater Forschung,
  Benchmarks, Experimenten, Laufzeitdaten und persönlicher Konfiguration getrennt.
- **V:** Die neue Produktidentität lautet `inference-brain` / Inference Brain.
- **V:** Diese Anforderungen werden vor der weiteren Umsetzung festgehalten.

## 2 Ausgangsstand und Ziel

### Vorhandene Grundlage

Im bereinigten Repository liegen ein Rust-Supervisor, CLI, TUI, eine Linux-Tray-App,
Control-Interface, Backend-Adapter, portable Konfigurationsbeispiele und
synthetische Tests. Der Kern enthält insbesondere Modellwechsel, Readiness,
Prozessverwaltung, Fallbacks, GPU-Leases, Telemetrie sowie backendabhängige
Kontext-Erhaltung und Hibernation.

Adaptercode ist für llama.cpp, vLLM, NInfer, FreeToken, Strata und PolyStrata
vorhanden. Strata und PolyStrata enthalten zusätzlich je einen eingebetteten
Python-Helfer. Externe
Kompatibilitätspatches sind separat unter `patches/` dokumentiert.

Der heutige Installer baut die Anwendung aus einem Checkout und installiert
die Linux-Tray-App. Er installiert keine Inferenzbackends. Die Konfiguration
erfolgt bislang wesentlich über TOML. Der aktuelle Kern verwendet unter anderem
Unix-Sockets, Linux-Prozessmechanismen, XDG-Pfade und D-Bus; ein Windows-Port ist
deshalb eine eigenständige technische Arbeit. Ein vollständiger grafischer
Einrichtungs- und Konfigurationsablauf ist noch nicht vorhanden.

### Zielzustand

- **PRD-001 — V:** Die Anwendung koordiniert lokale LLM-Laufzeiten und deren
  Modelle auf dem Rechner des Nutzers.
- **PRD-002 — V:** Mehrere Backend-Installationen und mehrere Modellprofile können
  gleichzeitig registriert sein. Ein Backendwechsel erfordert keine separate
  Produktinstallation und ersetzt nicht den gesamten Modellkatalog.
- **PRD-003 — V:** Alle unterstützten Nutzerfunktionen und Einstellungen sind über
  eine GUI erreichbar. Normaler Betrieb erfordert weder Terminalbefehle noch
  manuelles Bearbeiten von TOML, JSON oder Shell-Skripten.
- **PRD-004 — A:** Die GUI bietet sinnvolle Voreinstellungen und verständliche
  Erklärungen. Fortgeschrittene Optionen bleiben zugänglich, ohne den Einstieg
  mit sämtlichen Backenddetails zu belasten.
- **PRD-005 — V:** CLI, TUI und Headless-Betrieb bleiben als zusätzliche Zugänge
  erhalten. Die GUI benutzt dieselben fachlichen Abläufe und Garantien.
- **PRD-006 — A:** Installation und Betrieb sind unabhängig von einem
  Entwicklungscheckout. Endnutzer müssen keine Rust- oder Frontend-Toolchain
  installieren, um die fertige Anwendung zu nutzen.
- **PRD-007 — A:** Die Anwendung verwendet kompatible externe Inferenzruntimes;
  sie entwickelt keinen eigenen Inferenzkern als Voraussetzung für das Produkt.
- **PRD-008 — A:** Der erste Nutzerablauf endet bei einer tatsächlich nutzbaren
  lokalen Inferenzverbindung mit einer erfolgreichen Beispielantwort.

„Alles per GUI“ bezieht sich auf die von Inference Brain unterstützten
Produktabläufe und deren Konfiguration. Änderungen an externen Treibern,
gated Modellzugänge und nicht unterstützte Plattformkombinationen müssen
transparent behandelt werden. Ein unterstützter Standardablauf darf weder
Terminalbefehle noch manuelle Konfigurationsbearbeitung voraussetzen. Notwendige
externe Treiber- oder Zugangsaktionen werden über geeignete grafische Abläufe begleitet.

## 3 Plattformen und Hardware

- **PLT-001 — V:** Linux bleibt unterstützt.
- **PLT-002 — V:** Windows wird eine unterstützte Zielplattform mit nativ ausgeführter
  GUI und nativem Supervisor-/Control-Kern, einschließlich Einrichtung,
  Konfiguration und grundlegender Modellsteuerung. Eine native Oberfläche vor
  einem vollständig unter WSL laufenden Linux-Produkt erfüllt diese Anforderung
  nicht. Zusatzwege können ausdrücklich für einzelne externe Runtimes gewählt werden.
- **PLT-003 — A:** Für jede Zielplattform existiert ein installierbares Artefakt
  und ein dokumentierter, auf der Plattform tatsächlich geprüfter Ablauf.
- **PLT-004 — A:** Ein sinnvolles Windows-Release muss mindestens einen
  qualifizierten lokalen Backend-/Modellweg vom GUI-Setup bis zur Inferenz und
  sauberen Ressourcenfreigabe bieten.
- **PLT-005 — A:** Das Supportversprechen wird pro Kombination aus Betriebssystem,
  Architektur, Hardware, Backendversion und Modellformat beschrieben. Windows-
  Support bedeutet nicht automatisch, dass jedes externe Backend nativ auf
  Windows funktioniert.
- **PLT-006 — A:** Die GUI erkennt Hardware und notwendige Voraussetzungen,
  einschließlich verfügbarer GPU, Treiber, Arbeitsspeicher und Speicherplatz.
  Sie kann fehlende oder nicht unterstützte Voraussetzungen anzeigen, ohne
  selbst wegen fehlender CUDA- oder GPU-Libraries abzustürzen.
- **PLT-007 — A:** Nicht unterstützte Kombinationen werden vor Installation oder
  Modellstart erkennbar ausgeschlossen oder ausdrücklich als ungeprüft
  gekennzeichnet. Unbekannt wird nicht als erfolgreich geprüft dargestellt.
- **PLT-008 — A:** Dateidialoge, Pfadauflösung, Dateisperren, Prozessstart,
  Prozessende, Autostart, Tray und lokaler Control-Transport funktionieren
  betriebssystemspezifisch mit denselben fachlichen Garantien.
- **PLT-009 — A:** Windows-Pfade mit Laufwerksbuchstaben, Leerzeichen und Unicode
  sowie entsprechende Linux-Pfade werden korrekt behandelt. Argumente und
  Umgebungsvariablen werden ohne fragile Shell-Verkettung an Prozesse übergeben.
- **PLT-010 — A:** Linux-spezifische D-Bus-, `/proc`-, POSIX- oder Dateimodus-
  Annahmen gelangen nicht ungeprüft in gemeinsame Windows-Abläufe.
- **PLT-011 — A:** Linux- und Windows-Instanzen verfügen über passende private
  Konfigurations-, Daten-, Cache- und Log-Verzeichnisse; kein fest eingebauter
  Entwicklerpfad ist Voraussetzung.
- **PLT-012 — E:** Für die erste Qualifikation bieten sich Linux und Windows auf
  x86-64 mit einer NVIDIA-GPU an. Der genaue verpflichtende Hardwareumfang ist
  noch offen; CPU-, AMD-, Intel- und ARM-Unterstützung wird separat bewertet.
- **PLT-013 — E:** WSL2 oder ein anderer zusätzlicher Ausführungsweg darf für
  einzelne Windows-Backends angeboten werden, wenn er ausdrücklich gewählt,
  eingerichtet, dokumentiert und qualifiziert wird. Er darf nicht stillschweigend
  als native Backend-Unterstützung erscheinen.

Windows ist ein Releasekriterium für den vereinbarten Produktumfang. Ein
zwischenzeitlicher Linux-Prototyp ist als Zwischenstand zulässig; er ersetzt
die Windows-Anforderung nicht.

## 4 GUI und Bedienbarkeit

- **GUI-001 — V:** Eine grafische Desktop-Anwendung bietet den vollständigen
  Einrichtungsassistenten und die dauerhafte Konfiguration.
- **GUI-002 — V:** Nutzer können Backends installieren, erkennen, registrieren,
  konfigurieren, prüfen, aktualisieren und gegebenenfalls entfernen.
- **GUI-003 — V:** Nutzer können Modelle und Profile hinzufügen, bearbeiten,
  prüfen, auswählen und aus der Registrierung entfernen.
- **GUI-004 — V:** Start, Wechsel, Bereitschaft, Entladen, Neustart, Fallback und
  kontrolliertes Beenden sind über die GUI bedienbar.
- **GUI-005 — V:** Die vorhandenen unterstützten Einstellungen erhalten eine
  GUI-Darstellung. Dazu gehören Backend- und Modellpfade, Startparameter,
  Presets, Kontext, Ports, Modellkennungen, Recovery, Cache/Hibernation,
  Speicherquoten, Autostart und vorhandene Telemetrie-/Anzeigeeinstellungen.
  Ebenfalls erfasst sind Approval-Sidecar mit Modell/Preset/Port und Besitzregeln,
  Pre-start Hooks mit Timeout und ausgeschlossenen Modellen sowie unterstützte
  backend-/modellbezogene Umgebungsvariablen mit passender Geheimnisbehandlung.
- **GUI-006 — A:** Der Nutzer sieht den Unterschied zwischen Anwendung,
  Supervisor, Backend-Installation und gerade geladenem Modell.
- **GUI-007 — A:** Zustand und laufende Arbeit bleiben sichtbar: nicht
  eingerichtet, installiert, prüfbereit, ladend, restaurierend, bereit,
  schlafend, gestoppt, GPU verliehen oder fehlgeschlagen.
- **GUI-008 — A:** Lang laufende Downloads, Builds, Modellstarts, Cache-Arbeiten
  und Updates blockieren die Oberfläche nicht. Fortschritt und die verfügbaren
  Aktionen passen zur tatsächlichen Phase.
- **GUI-009 — A:** Formulare prüfen Eingaben früh und zeigen Fehler am betroffenen
  Feld. Änderungen werden nachvollziehbar gespeichert oder vollständig
  verworfen; ein fehlerhafter Entwurf ersetzt nicht die letzte gültige Konfiguration.
- **GUI-010 — A:** Auswirkungen auf ein laufendes Modell werden vor Anwendung
  erkennbar. Einstellungen, die einen Neustart benötigen, lösen ihn nicht
  überraschend aus.
- **GUI-011 — A:** Installation und Einrichtung sind wiederholbar. Zurück,
  Abbrechen, erneutes Öffnen und Wiederaufnahme erzeugen keine doppelte
  Registrierung oder widersprüchliche Zustände.
- **GUI-012 — A:** Tastaturbedienung, sichtbarer Fokus, verständliche Beschriftungen,
  zugängliche Kontraste und lesbare Größen werden berücksichtigt. Zustand und
  Fehler werden nicht allein durch Farbe kommuniziert.
- **GUI-013 — A:** Fehlertexte nennen Ursache, betroffenen Vorgang und einen
  konkreten nächsten Schritt. Technische Details sind bei Bedarf erreichbar,
  ohne einen normalen Nutzer zuerst mit Rohlogs oder Stacktraces zu konfrontieren.
- **GUI-014 — A:** Die Oberfläche bleibt auf üblichen Fenstergrößen und
  Windows-Anzeigeskalierungen nutzbar.
- **GUI-015 — E:** Deutsch und Englisch sind sinnvolle erste Oberflächensprachen.
  Verbindlicher Sprachumfang und Übersetzungsstrategie sind offen.
- **GUI-016 — E:** Eine zurückhaltende, hochwertige Gestaltung und konsistente
  Fortschritts-, Leer- und Fehlerzustände sollen das Produkt tragen. Ein
  bestimmtes Framework oder ein fertiges visuelles Design ist noch nicht gewählt.
- **GUI-017 — V:** Der vorhandene Context Probe ist für geeignete Backends über
  die GUI nutzbar: Schätzung, ausdrücklicher Start, Abbruch, Ergebnisprüfung und
  Anwendung einer Empfehlung. Inferenz-/GPU-Arbeit und Konfigurationsschreiben
  sind getrennte, sichtbare Effekte und benötigen die jeweilige Nutzerauswahl.
- **GUI-018 — A:** Für jedes im Release unterstützte Produktfeature gibt es eine
  zugeordnete GUI-Bedienung und einen dokumentierten Plattform-/Capability-Status.
  Ein Feature gilt nicht allein durch seine CLI-Verfügbarkeit als GUI-fertig.

### GUI Funktionsabdeckung

Diese Matrix ist Teil von **ACC-05**. Sie wird während der Umsetzung um
konkrete GUI-Abläufe, Plattformgrenzen und Abnahmen ergänzt. Nicht verfügbare
externe Fähigkeiten werden begründet gekennzeichnet; ein unterstütztes Feature
wird nicht stillschweigend aus der GUI-Abnahme gestrichen.

| Feature und Einstellungen | Erforderliche GUI-Bedienung | Anforderungen |
| --- | --- | --- |
| Backend-Installation und Registrierung | Erkennen, übernehmen, installieren, prüfen, Version/Variante wählen, aktualisieren, entfernen | GUI-002, BE-001 bis BE-009, INS-001 bis INS-013 |
| Modelle und Artefakte | Dateien/Verzeichnisse auswählen, zusätzliche Artefakte zuordnen, Profile hinzufügen und bearbeiten | GUI-003, MOD-001 bis MOD-012 |
| Startparameter und Presets | Unterstützte Optionen, Kontext, Sampling/Reasoning, Modellkennung, Ports und fortgeschrittene Argumente bearbeiten | GUI-005, MOD-005 bis MOD-011 |
| Private Pfade und Umgebung | Wirksame Verzeichnisse und unterstützte Umgebungswerte bearbeiten; Geheimnisse schützen | GUI-005, MOD-009, DIA-005 bis DIA-008 |
| Modell-Lebenszyklus | Starten, wechseln, warten, entladen, neu starten, Fallback wählen, kontrolliert beenden | GUI-004, RUN-001 bis RUN-013 |
| Approval-Sidecar | Modell, Preset, Port und Besitzstatus konfigurieren/anzeigen | GUI-005, RUN-007 bis RUN-009 |
| Pre-start Hooks | Hooks, Timeout und Modell-Ausnahmen konfigurieren; Wirkung und Fehler anzeigen | GUI-005, MOD-009 bis MOD-011 |
| Context Probe | Schätzung, ausdrückliche Inferenzprüfung, Abbruch, Ergebnisse und bestätigte Anwendung | GUI-017, MOD-010, QA-010 |
| GPU-Leases | Halter/Freigabe/Resume anzeigen, ausdrücklich freigeben oder zurücknehmen | GPU-001 bis GPU-005 |
| Cache und Hibernation | Policy, Idle-Zeit, Archive, Quoten, Exportstatus, Wake und Löschung bedienen | CCH-001 bis CCH-009 |
| Telemetrie und Historie | Verfügbare Werte, Aktualität, Energie/Kosten und Anzeigeeinstellungen bedienen | GPU-006 bis GPU-009 |
| Leistungsaufsicht | Vorhandene unterstützte Host-Leistungsintegration konfigurieren und ihren Zustand anzeigen; zusätzliche Job-Abläufe ausdrücklich auswählen | GUI-005, GPU-009, DEC-14 |
| Diagnose und Logs | Zustand, verständliche Fehler, lokale Details und geprüften Diagnoseexport anzeigen | GUI-013, DIA-002 bis DIA-004 |
| App und Hintergrundbetrieb | Anmeldung/Autostart, Tray, Fenster und Beendigungsverhalten konfigurieren | GUI-005, RUN-008 bis RUN-012 |
| Client-Verbindung | Inferenzadresse, Modellkennung und unterstützte Beispiele anzeigen/kopieren | API-004 bis API-008 |

## 5 Einrichtungsassistent

Der vorgesehene Ablauf ist:

1. Rechner und Voraussetzungen prüfen.
2. Vorhandene Backends und Modelle zur Übernahme anbieten.
3. Geeignete Backends auswählen.
4. Gewählte Backends installieren oder registrieren.
5. Modelle auswählen und kompatible Profile vorbereiten.
6. Konfiguration und Artefakte prüfen.
7. Nach einer ausdrücklichen Startaktion das gewählte Modell laden.
8. Bereitschaft, Inferenzadresse und Modellkennung anzeigen; eine erste Antwort ausprobieren.

- **SET-001 — V:** Alle Schritte dieses unterstützten Standardablaufs sind per
  GUI durchführbar.
- **SET-002 — A:** Die Erkennung bestehender Installationen ist zunächst lesend.
  Der Nutzer bestimmt, welche Installation übernommen wird.
- **SET-003 — A:** Vorhandene Modellgewichte und Backend-Checkouts müssen für die
  Übernahme weder verschoben noch dupliziert werden.
- **SET-004 — A:** Vor einem Download werden Zielort, benötigter Platz, bekannte
  Downloadgröße und gewählte Version angezeigt. Eine Schätzung bleibt als
  solche erkennbar.
- **SET-005 — A:** Empfehlungen beruhen auf einer dokumentierten
  Kompatibilitätsbasis. Der Assistent erklärt relevante Unterschiede, etwa
  Modellformate, Funktionsumfang und zusätzliche Artefakte.
- **SET-006 — A:** Ein vorgeschlagenes Backend darf abgewählt werden. Es werden
  nur ausgewählte Backends und ausdrücklich gewählte Modellartefakte installiert.
- **SET-007 — A:** Der Assistent kann ohne Modellstart installieren und konfigurieren.
  Inferenz, GPU-Prüfungen oder Modelltests werden als eigener Schritt ausgeführt.
- **SET-008 — A:** Eine bereits laufende fremde oder vorhandene Modellinstanz wird
  erkannt und nicht ungefragt beendet, ersetzt oder umkonfiguriert.
- **SET-009 — A:** Eine Wiederaufnahme übernimmt bereits abgeschlossene Schritte
  und erklärt, welche Arbeit nach einem Abbruch noch fehlt.
- **SET-010 — A:** Am Ende werden tatsächlicher Zustand, noch offene Voraussetzungen,
  Inferenzadresse und relevante Modellkennung angezeigt. Spawn allein wird
  nicht als fertige Einrichtung ausgegeben.
- **SET-011 — A:** Die Anwendung bleibt auch nach dem Assistenten vollständig
  konfigurierbar; der Assistent ist erneut aufrufbar.

## 6 Backendumfang und Unterstützungsmodell

| Backend | Ausgangsstand | Verpflichtung für den Ausbau |
| --- | --- | --- |
| llama.cpp | Adapter vorhanden | Erhalten; GUI-Einrichtung und Installation für qualifizierte Plattformwege |
| vLLM | Adapter vorhanden | Erhalten; GUI-Einrichtung und Installation für qualifizierte Plattformwege |
| NInfer | Adapter vorhanden | Erhalten; GUI-Einrichtung, Installation und Artefaktprüfung für qualifizierte Plattformwege |
| FreeToken | Adapter vorhanden | Erhalten; GUI-Einrichtung und isolierte Python-/Runtime-Installation für qualifizierte Plattformwege |
| Strata | Adapter und eingebetteter Helfer vorhanden | Erhalten; GUI-Einrichtung einschließlich Runtime- und erforderlicher Artefaktpfade für qualifizierte Plattformwege |
| PolyStrata | Adapter und eingebetteter Helfer vorhanden; verwaltete Installation unter Windows (gepinntes Archiv) und unter Linux (aus gepinntem Quellcode auf dem PC gebaut), daneben Übernahme vorhandener Installationen | Erhalten; Einrichtung über das Installationsrezept oder über vorhandene Runtime-Pfade; die Linux-Installation baut mit CUDA Toolkit, CMake, Ninja und Compiler des PCs, installiert diese nie selbst und prüft sie vor dem Download; die Qualifikation durch einen Lauf über den Installer steht aus |
| Ollama | Kein Adapter im aktuellen Kern | Empfehlung zur Erweiterung; Prozess-/Modellbesitz und API-Steuerung gesondert entwerfen |
| SGLang | Kein Adapter im aktuellen Kern | Empfehlung zur Erweiterung; Unterstützung und Priorität noch entscheiden |

Die Tabelle behauptet keine bereits vorhandene automatische Installation oder
Windows-Qualifikation. Welche nativen oder zusätzlichen Windows-Ausführungswege
die einzelnen externen Projekte tatsächlich erlauben, wird vor Umsetzung der
jeweiligen Installationsrezepte anhand ihrer Dokumentation und realer Prüfungen
festgestellt.

- **BE-001 — V:** Die sechs bestehenden Adapter und ihre benötigten Helfer bleiben
  erhalten. Nicht auf jeder Plattform verfügbare Funktionen werden begründet
  dargestellt, statt den Adapter pauschal zu entfernen.
- **BE-002 — V:** Automatische Backend-Installation gehört zum Produktumfang.
  Für jede als installierbar angebotene Plattformkombination existiert ein
  qualifiziertes, reproduzierbares Installationsrezept.
- **BE-003 — A:** Die Supportmatrix unterscheidet Adapter vorhanden, Runtime
  entdeckt, installiert, Version kompatibel, einzelne Funktion verfügbar und
  Kombination tatsächlich qualifiziert.
- **BE-004 — A:** Unterstützung wird pro Funktion angegeben: Modellformat,
  Start/Stop, Readiness, Streaming, Telemetrie, Kontext-Export, Hibernation,
  GPU-Leases, Vision und sonstige angebotene Fähigkeiten.
- **BE-005 — A:** Eine unbekannte Version bekommt nachvollziehbare Grenzen.
  Eine Funktion wird nicht aufgrund des Backend-Namens allein als geprüft versprochen.
- **BE-006 — A:** Gepatchte und unveränderte Runtime-Varianten sind unterscheidbar.
  Abhängigkeiten von externen Patches und deren Grenzen werden dokumentiert.
- **BE-007 — A:** Mehrere Installationen desselben Backends mit unterschiedlichen
  Versionen oder Varianten können eindeutig registriert werden.
- **BE-008 — A:** Benutzerverwaltete Installationen und durch Inference Brain
  verwaltete Installationen haben unterschiedliche Änderungsrechte.
- **BE-009 — A:** Unverfügbare Telemetrie oder Exportfunktionen werden als
  unverfügbar angezeigt; fehlende Messungen werden nicht als Null interpretiert.
- **BE-010 — E:** Bestehende externe Backenddienste können später als ausdrücklich
  angebundene Laufzeiten unterstützt werden. Beobachtung, Modellsteuerung und
  Besitz des Serverprozesses sind dabei getrennte Fähigkeiten.

## 7 Installation und Runtime-Verwaltung

- **INS-001 — V:** Nutzer können unterstützte Backends über die GUI automatisch
  installieren lassen, einschließlich der für das angebotene Rezept benötigten
  Benutzerumgebung und Laufzeitabhängigkeiten.
- **INS-002 — A:** Rezepte nennen Betriebssystem, Architektur, Voraussetzungen,
  Version, Quelle, Zielpfade und mögliche zusätzliche Artefakte.
- **INS-003 — A:** Eigene Runtime-Installationen sind voneinander isoliert.
  Insbesondere Python-Backends teilen nicht ungeprüft eine globale Paketumgebung.
- **INS-004 — A:** Installationsfortschritt, Download, Entpacken, gegebenenfalls
  Build und abschließende Validierung sind erkennbar. Rohlogs können bei Bedarf
  lokal eingesehen werden.
- **INS-005 — A:** Unvollständige oder fehlgeschlagene Installationen erscheinen
  nicht als fertig. Abbruch und Wiederholung haben definierte Aufräumregeln.
- **INS-006 — A:** Veröffentlichte Installationsartefakte werden anhand verfügbarer
  Integritätsinformationen geprüft. Quelle, Version und Integritätsstatus bleiben
  nachvollziehbar.
- **INS-007 — A:** Updates werden vorbereitet und geprüft, bevor eine bestehende
  Installation ersetzt wird. Ein Rückweg zur vorherigen funktionierenden
  Version wird unterstützt, soweit das gewählte Rezept dies ermöglicht.
- **INS-008 — A:** Updates erhalten Registrierungen, Einstellungen, Modelle und
  private Daten. Ein aktives Modell wird nicht automatisch für ein Update beendet.
- **INS-009 — A:** Eine extern verwaltete Installation wird nicht ungefragt
  überschrieben, gepatcht oder gelöscht. Die Anwendung kann sie übernehmen,
  prüfen und den Nutzer über Änderungen informieren.
- **INS-010 — A:** Modellgewichte werden nicht als Nebenwirkung einer
  Backend-Installation geladen. Separate, ausdrücklich angebotene Modelldownloads
  zeigen ihren Umfang und Status.
- **INS-011 — A:** Änderungen an Systemtreibern, Diensten, systemweiter Umgebung
  oder anderen privilegierten Einstellungen werden gesondert erklärt und
  ausdrücklich freigegeben. Ein Standardrezept hält Änderungen möglichst im
  Benutzerbereich.
- **INS-012 — A:** Backend-Deinstallation unterscheidet Entfernen der Registrierung,
  Entfernen einer eigenen Runtime und Löschen von Modell-/Nutzerdaten.
  Fremde Installationen werden dabei nicht als eigene Ressourcen behandelt.
- **INS-013 — A:** Verbleibender und benötigter Speicherplatz werden vor großen
  Arbeiten geprüft. Temporäre Dateien und Downloadreste haben begrenzte,
  nachvollziehbare Aufräumregeln.

## 8 Modellverwaltung und Konfiguration

- **MOD-001 — V:** Bestehende lokale GGUF-Dateien, Modellverzeichnisse und
  backendabhängige Artefakte können über Dateidialoge registriert werden.
- **MOD-002 — A:** Mehrere Modelle und Backendprofile werden hinzugefügt, ohne
  bestehende Konfigurationen oder Einträge zu verlieren.
- **MOD-003 — A:** Identität, Anzeigename, Client-Modellkennung, Artefaktquelle
  und ausführende Runtime sind klar unterscheidbar und eindeutig auflösbar.
- **MOD-004 — A:** Vorhandene Metadaten werden, soweit möglich, zur Vorbereitung
  von Formularen genutzt. Schätzungen etwa zur Speicherbelegung werden nicht
  als garantierte Kapazität ausgegeben.
- **MOD-005 — V:** Modellparameter und unterstützte Presets sind per GUI
  bearbeitbar, einschließlich Kontext, Ports, GPU-/Speicheroptionen und
  unterstützter Sampling-/Reasoning-Optionen.
- **MOD-006 — A:** Die GUI zeigt backendabhängige Felder und benötigte zusätzliche
  Artefakte wie Projektoren, Tokenizer, Pack- oder MTP-Dateien.
- **MOD-007 — A:** Backend- und Modellkompatibilität wird vor einem Start geprüft.
  Fehlende Artefakte und ungültige Werte stoppen nicht zuerst das laufende Modell.
- **MOD-008 — A:** Fortgeschrittene Backendargumente können in einer GUI bearbeitet
  und geprüft werden. Standardabläufe benötigen keine Kenntnis interner
  TOML-Felder oder einer bestimmten Shell-Syntax.
- **MOD-009 — A:** Einstellungen zeigen ihre wirksame Herkunft und Überschreibungen,
  etwa Modellprofil, Preset, lokaler Pfad oder Umgebung. Eine scheinbar gespeicherte,
  aber durch eine andere Quelle überstimmte Änderung bleibt nicht verborgen.
- **MOD-010 — A:** Persistente Änderungen erfolgen atomar mit Validierung und
  Erkennung konkurrierender Änderungen. Letzte gültige Einstellungen bleiben
  bei Fehlern verfügbar.
- **MOD-011 — A:** Port, Pfad, Defaultmodell, Fallback, Modelldiscovery und
  relevante globale Einstellungen sind per GUI konfigurierbar.
- **MOD-012 — A:** Entfernen einer Registrierung löscht keine Gewichte. Tatsächliches
  Löschen von Artefakten ist ein ausdrücklich bestätigter eigener Vorgang.
- **MOD-013 — E:** Optionale Modelldownloads aus geeigneten Quellen können den
  Einstieg ergänzen. Quellen, Authentifizierung, Versionen, Wiederaufnahme,
  Integritätsprüfung und Umgang mit Modelllizenzen müssen davor entworfen werden.
- **MOD-014 — E:** Backendabhängige Modellvorbereitung kann später geführt
  angeboten werden. Eigene Trainings- oder Quantisierungsverfahren sind kein
  bereits bestätigter Bestandteil des ersten Produkts.

## 9 Lebenszyklus und Prozessbesitz

- **RUN-001 — V:** Start, Wechsel, Neustart, Entladen, Fallback und Shutdown
  behalten definierte, sichtbare Bedeutungen.
- **RUN-002 — A:** „Modell stoppen“ in der GUI führt nachvollziehbar zum Entladen.
  Ein Fallback ist eine ausdrücklich andere Auswahl; historische CLI-Semantik
  wird dokumentiert oder kontrolliert migriert.
- **RUN-003 — V:** Erzeugter Prozess und tatsächlich bereites Modell werden
  unterschieden. Bei verfügbarer Kontext-Restaurierung wird auch diese Phase sichtbar.
- **RUN-004 — A:** Ein wartender Start/Wechsel bestätigt die angeforderte
  Modellidentität und Generation. Ein bereits bereites altes Modell oder ein
  unerwarteter Fallback zählt nicht als erfolgreicher Wechsel zum Zielmodell.
- **RUN-005 — A:** Zeitüberschreitung, Abbruch und noch laufende Arbeit sind
  unterscheidbar. Ein Client-Timeout wird nicht fälschlich als Abbruch des
  bereits angenommenen Vorgangs dargestellt.
- **RUN-006 — V:** Ungültige Ersatzkonfigurationen werden vor dem Abbau der
  laufenden Instanz geprüft. Der bisherige Betrieb bleibt bei solcher Ablehnung erhalten.
- **RUN-007 — V:** Es werden nur eigene Prozesse und zugehörige Ressourcen
  beendet. Prozessidentität und Besitz sind auf beiden Plattformen nachvollziehbar.
- **RUN-008 — A:** Beenden der Anwendung, unerwarteter Elternprozessverlust,
  Neustart und fehlgeschlagener Start hinterlassen keine unkontrollierten eigenen
  Kindprozesse oder verwaisten Backendinstanzen.
- **RUN-009 — V:** Die laufende Oberfläche und Statusabfragen bleiben während
  langsamer Lebenszyklusarbeit bedienbar.
- **RUN-010 — V:** Recovery ist eine ausdrückliche, über die GUI konfigurierbare
  Policy. Unerwarteter Backendausstieg wird sichtbar; automatische Neustarts
  werden nicht als unveränderbare Standardreaktion vorausgesetzt.
- **RUN-011 — A:** Doppelstarts und mehrere gleichzeitig offene Produktinstanzen
  haben kontrollierte Besitzregeln. Konflikte werden verständlich angezeigt.
- **RUN-012 — A:** Start bei Anmeldung und Hintergrundbetrieb sind bewusste
  Nutzereinstellungen. Installation aktiviert sie nicht stillschweigend.
- **RUN-013 — E:** Eine generationbezogene Wartefunktion für CLI und externe
  Clients ergänzt die GUI; konkrete Befehlsnamen und Protokollerweiterungen
  werden separat festgelegt.

## 10 GPU Ressourcen und Telemetrie

- **GPU-001 — V:** GPU-Leases und kontrollierte Freigabe/Wiederaufnahme bleiben
  als Produktfunktionen erhalten.
- **GPU-002 — V:** Die GUI zeigt ausgeliehene Ressourcen, Halter, Grund, laufende
  Freigabe und ausstehende Wiederaufnahme, soweit die Plattform diese Daten liefert.
- **GPU-003 — V:** Ein Lease wird erst nach erfüllter Freigabebedingung gewährt.
  Mehrere Halter, Halterende und explizite Rücknahme haben definierte Regeln.
- **GPU-004 — V:** Während einer Ausleihe verhindern passende Konfliktregeln
  einen ungewollten Modellstart. Shutdown und ausdrücklicher Stop behalten Autorität.
- **GPU-005 — A:** Speichergrenzen, fehlende GPU-Daten und ausbleibende
  Wiederaufnahme werden nachvollziehbar dargestellt. Eine beobachtete
  Speicherfreigabe wird nicht mit einem bloß beendeten Prozess verwechselt.
- **GPU-006 — V:** Unterstützte Telemetrie bleibt erhalten: Modellzustand,
  Ladefortschritt, Prefill/Decode, Anfragen, GPU-/Speicherbelegung und
  entsprechende Verlaufsauswertungen.
- **GPU-007 — A:** Werte tragen nachvollziehbare Herkunft und Aktualität.
  Nicht verfügbare oder veraltete Werte unterscheiden sich von echten Nullwerten.
- **GPU-008 — V:** Vorhandene Energie-/Kostenfunktionen und unterstützte
  Anzeigeeinstellungen sind per GUI erreichbar. Fehlt eine Messquelle,
  behauptet die Anwendung keine vollständige Messung.
- **GPU-009 — A:** Plattformabhängige Leistungs-/Energieintegration bleibt hinter
  einem passenden Interface. Fehlende Betriebssystemfunktionen werden nicht
  durch unkontrollierte Systemänderungen ersetzt.
- **GPU-010 — E:** Für den ersten Produktausbau ist eine einzelne primäre GPU
  eine sinnvolle Grenze. Gleichzeitige Mehrmodell-, MehrGPU- oder verteilte
  Planung ist noch nicht als verbindlicher Produktumfang beschlossen.

## 11 Cache Hibernation und private Zustände

- **CCH-001 — V:** Vorhandene backendabhängige Kontext-Erhaltung bei Wechseln
  sowie Hibernation bleiben erhalten.
- **CCH-002 — V:** Aktivierung, Idle-Zeit, Speicherort, Anzahl gespeicherter
  Kontexte, Größenquoten und Verhalten ohne Exporter sind per GUI einstellbar.
- **CCH-003 — A:** Die GUI erklärt, ob eine Runtime native Zustände sichern und
  nach einem Neustart tatsächlich wiederverwenden kann. Ein erfolgreicher
  SAVE-/RESTORE-Aufruf allein gilt nicht als Nachweis gesparter Prefix-Verarbeitung.
- **CCH-004 — V:** Restore, kalter Start und nicht unterstützte Wiederverwendung
  werden unterschieden. Kompatibilitätsprüfungen berücksichtigen Modell,
  wirksame Startkonfiguration und passende Konversationsidentität.
- **CCH-005 — V:** Inferenzaktivität, wartende Arbeit und laufende Antworten
  bestimmen die Idle-Policy. Status- und Discovery-Abfragen laden kein
  schlafendes Modell nur wegen ihrer Abfrage.
- **CCH-006 — V:** Lease, manueller Stop, fehlgeschlagener Start und Shutdown
  werden nicht durch einen automatischen Wake-Versuch übergangen.
- **CCH-007 — A:** Persistente Archive, temporäre Ablage, Speicherbedarf und
  Aufräumregeln sind nachvollziehbar. Geschützte aktive oder schlafende Kontexte
  werden nicht als gewöhnliche alte Cachedateien gelöscht.
- **CCH-008 — A:** Dateibesitz, Zugriffsrechte, atomare Veröffentlichung und
  Fehler bei Schreiben, Cleanup oder Wiederherstellung haben auf Linux und
  Windows gleichwertige Schutzwirkung.
- **CCH-009 — A:** Nutzer können Cachezustände prüfen und ausdrücklich entfernen.
  Die Anwendung erklärt, dass native Zustände sensible Inferenzdaten enthalten können.

## 12 Lokale Schnittstellen und Clientintegration

- **API-001 — V:** Das Control-Interface bleibt verfügbar; die GUI und zusätzliche
  Clients sprechen denselben fachlichen Vertrag.
- **API-002 — A:** Lokaler Control-Transport wird plattformgerecht umgesetzt.
  Die fachlichen Zustände und Fehler bleiben unabhängig von Unix-Socket,
  Windows-Transport oder einer später gewählten Alternative.
- **API-003 — A:** Der Control-Zugang ist standardmäßig lokal und für den
  berechtigten Nutzer geschützt. Netzwerkfreigaben sind explizite Einstellungen.
- **API-004 — A:** Die GUI zeigt Inferenzadresse, Modellkennung und die tatsächlich
  unterstützten Inferenzendpunkte. Beispiele sind direkt nutzbar und kopierbar.
- **API-005 — A:** Modellwechsel, Hibernation und Wake haben einen dokumentierten
  Vertrag für Inferenzclients, einschließlich Streaming und Fehlersituationen.
- **API-006 — A:** Ein gemeinsamer lokaler Zugang soll Clients möglichst vor
  internen Portwechseln schützen. Die unterstützten API-Dialekte werden pro
  Backend transparent angegeben; Gleichheit wird nicht pauschal behauptet.
- **API-007 — A:** Fehler sind für GUI und Clients strukturiert und stabil
  unterscheidbar. Versions- und Fähigkeiteninformationen ermöglichen eine
  nachvollziehbare Kompatibilitätsprüfung.
- **API-008 — E:** Eine zusätzliche generische Anbindung vorhandener lokaler
  OpenAI-kompatibler Endpunkte ist sinnvoll zu prüfen. Daraus folgt nicht
  automatisch Prozessbesitz, GPU-Lease-Unterstützung oder ein nativer Exporter.

## 13 Architektur und langfristige Wartbarkeit

- **ARC-001 — V:** Umsetzung und Dokumentation sollen langfristig wartbarer
  werden. Ein vollständiger Neubau des vorhandenen Laufzeitkerns ist nicht als
  notwendige Vorbedingung beschlossen.
- **ARC-002 — A:** Installation, Update, Modellregistrierung und Konfigurations-
  änderung haben gemeinsame fachliche Interfaces. Diese Abläufe werden nicht
  getrennt als Shellbefehle im GUI-Frontend neu implementiert.
- **ARC-003 — A:** Gemeinsame Produktlogik ist von betriebssystemspezifischen
  Prozessen, Dateizugriffen, IPC, Tray, Autostart und Leistungsintegration getrennt.
- **ARC-004 — A:** Backendunterschiede bleiben in Adapter- und Capability-
  Deklarationen konzentriert. Supportinformationen berücksichtigen zusätzlich
  die konkret installierte Version und nachgewiesene Funktionen.
- **ARC-005 — E:** Ein gemeinsamer aufgelöster Startzustand kann Modell,
  Runtime, Port, Kontext, wirksame Optionen, Herkunft und finalen Aufruf tragen.
  Doctor, Dry-Run, Start, Anzeige und Cacheidentität sollten dieselbe
  Auflösung benutzen. Der genaue Typ und die schrittweise Migration sind offen.
- **ARC-006 — E:** Ressourcen eines Modellstarts können in einem klaren
  Besitzobjekt mit Generation, Prozess, Readiness, Telemetrie und
  Cache-Verpflichtungen zusammengefasst werden. Die bestehende serialisierte
  Lebenszyklusarbeit und unabhängige Statusveröffentlichung bleiben erhalten.
- **ARC-007 — A:** Große Module werden anhand realer Verantwortung aufgeteilt.
  Allein die Länge einer Datei, insbesondere ihrer Tests, rechtfertigt keine
  Architekturänderung.
- **ARC-008 — A:** Fortschritt, Ergebnis, Abbruch und Wiederaufnahme lang laufender
  Produktvorgänge sind fachlich modelliert und zwischen GUI und Kern konsistent.
- **ARC-009 — A:** Versionierung und Migration von Konfiguration, Installations-
  metadaten, Historie, Cache und Control-Vertrag werden vor einem öffentlichen
  Kompatibilitätsversprechen definiert.
- **ARC-010 — A:** Ein Update oder eine Migration erkennt konkurrierende
  Änderungen, schützt private Einstellungen und hat einen dokumentierten Rückweg.
- **ARC-011 — E:** GUI-Framework, Frontendstack, Packaging und konkrete Windows-
  Implementierung werden anhand der Anforderungen entschieden. Tauri, eine
  andere Webview-Lösung oder ein natives Toolkit sind noch keine gewählte Grundlage.
- **ARC-012 — E:** Dynamische Plugins oder eine frei ausführbare externe
  Adapterplattform sind kein bereits bestätigtes Muss. Die vorhandenen
  unterschiedlichen Adapter bilden zuerst das reale gemeinsame Interface.

## 14 Diagnose Datenschutz und bestehende Installationen

- **DIA-001 — V:** Die bestehende private Installation, ihre Prozesse, Gewichte,
  Backend-Checkouts und Konfiguration bleiben während des Produktausbaus erhalten.
- **DIA-002 — A:** Doctor und GUI-Diagnose können Konfiguration und Voraussetzungen
  prüfen, ohne standardmäßig ein Modell zu laden oder Inferenz auszulösen.
- **DIA-003 — A:** Fehlerbehebung deckt fehlende Programme/Artefakte, falsche
  Version, ungültige Konfiguration, Portkonflikt, Speichermangel, verzögerte
  Readiness, Cachefehler und ausbleibenden Lease-Resume ab.
- **DIA-004 — A:** Ein lokaler Diagnosebericht kann Produktversion, Plattform,
  Runtime-Versionen, Fähigkeiten und relevante Fehler zusammenfassen.
  Rohprompts, Zugangsdaten oder ungekürzte Konversationen werden nicht
  automatisch Bestandteil eines teilbaren Berichts.
- **DIA-005 — V:** Private Pfade, Zugangsdaten, Modellgewichte, Konversationen,
  native Zustände, Rohlogs und Benchmarkartefakte bleiben außerhalb des Produkt-Git.
- **DIA-006 — A:** Nutzerdaten werden standardmäßig lokal verarbeitet und gehalten.
  Downloads, externe Modellauflösung und freiwillige Exporte werden als solche sichtbar.
- **DIA-007 — A:** Eine normale Installation erfordert kein Produkt-Cloudkonto.
  Zugangsdaten für freiwillig gewählte externe Modellquellen werden gesondert
  behandelt und sicher gespeichert; deren Umsetzung bleibt zu entscheiden.
- **DIA-008 — A:** Änderungen, die Daten löschen, fremde Ressourcen betreffen
  oder erhöhte Rechte benötigen, haben explizite Nutzerauswahl und klare Folgen.
- **DIA-009 — A:** Bereinigung und Deinstallation behandeln eigene Artefakte,
  übernommene Installationen und fremde Dateien unterschiedlich.

## 15 Dokumentation

- **DOC-001 — V:** Die Dokumentation wird als Teil des Produktausbaus verbessert
  und mit dem tatsächlichen Verhalten synchron gehalten.
- **DOC-002 — A:** Ein vollständiges Tutorial führt auf Linux und Windows vom
  installierten Produkt bis zur ersten Antwort, ohne Source-Lektüre oder
  zusätzliche Erklärungen des Maintainers.
- **DOC-003 — A:** Ein Mehrbackend-Tutorial zeigt mindestens zwei registrierte
  Backends/Modelle und einen verlässlichen Wechsel, ohne den Katalog zu ersetzen.
- **DOC-004 — A:** How-to-Anleitungen behandeln Backendübernahme/-installation,
  Modellregistrierung, Konfiguration, Clientanbindung, GPU-Leases, Cache,
  Update, Rollback und Fehlerbehebung.
- **DOC-005 — A:** Eine Referenz beschreibt CLI, Control-Vertrag,
  Konfigurationsschema, Umgebungsvariablen, Defaults und Backend-Kompatibilität.
- **DOC-006 — A:** Architekturtexte erklären Prozessbesitz, Lebenszyklus,
  Readiness, Adapter, Ressourcenfreigabe, Cache und Plattformunterschiede.
- **DOC-007 — A:** Betriebssystem- und backendabhängige Grenzen sind sichtbar.
  Dokumentation behauptet weder allgemeine Windows-Verfügbarkeit noch native
  Kontext-Erhaltung ohne passende Evidenz.
- **DOC-008 — A:** Dokumentierte Befehle, Beispiele und interne Links werden
  geprüft. Widersprüche zwischen Hilfe, Startkatalog und Referenz sind Befunde,
  die vor einer Freigabe behoben werden.
- **DOC-009 — A:** Neue Features und Änderungen an bestehendem Verhalten enthalten
  passende Dokumentationsänderungen und gegebenenfalls Migrationshinweise.
- **DOC-010 — A:** Messungen werden nur mit Datum, Hardware, Backend-/Modellrevision,
  Einstellungen und Methode veröffentlicht. Private Rohversuche werden nicht
  zur öffentlichen Dokumentation kopiert.
- **DOC-011 — E:** Die vorgeschlagene Gliederung ist `tutorials/`, `how-to/`,
  `reference/` und `architecture/`. Die endgültige Dateistruktur kann während
  der Umsetzung angepasst werden, solange diese Nutzerabsichten abgedeckt bleiben.
- **DOC-012 — A:** Diese Anforderungsbasis bleibt auffindbar und wird bei neuen
  Entscheidungen aktualisiert; Änderungen benennen betroffene IDs und Abnahmen.

### Bekannte Ausgangslücken der Dokumentation

Die folgenden bereits identifizierten Punkte bleiben bis zu ihrer Korrektur
als konkrete Arbeiten unter **DOC-002**, **DOC-003** und **DOC-008** erhalten:

- Der heutige Einstieg endet wesentlich bei Status/TUI; das Tutorial für den
  ersten tatsächlichen Inferenzaufruf fehlt.
- Die optionalen Backend-Beispiele ersetzen den Startkatalog. Ein kombiniertes
  Mehrbackend-Beispiel mit Erhalt vorhandener Einträge fehlt.
- Die Konfigurationsreferenz beschreibt `--socket` für Control-Kommandos,
  während deren aktueller Einstieg die Socket-Umgebungsvariable verwendet.
- Die Launcher-Hilfe nennt zusätzliche Presets, obwohl der Starterkatalog
  nur `balanced` enthält.

## 16 Distribution und öffentlicher Repositoryumfang

- **REL-001 — V:** Produktentwicklung erfolgt im separaten `inference-brain`-
  Repository mit der neuen Identität. Die private Forschungs-/Betriebshistorie
  wird nicht als Git-Historie übernommen.
- **REL-002 — V:** Produktnamen, Binärnamen, Umgebungspräfixe, App-Einträge,
  Konfigurationsnamen, Control-Zugang und Darstellung sind konsistent benannt.
  Externe Protokoll-/Patchkennungen und notwendige Attribution behalten ihre Bedeutung.
- **REL-003 — A:** Linux und Windows erhalten versionierte Release-Artefakte,
  passende Installations-/Updatewege und eine nachvollziehbare Herkunft.
- **REL-004 — A:** GUI-/Runtime-Voraussetzungen des ausgelieferten Produkts werden
  durch Packaging oder den dokumentierten Assistenten behandelt. Ein fertiges
  Release setzt keinen Entwicklungscheckout voraus.
- **REL-005 — A:** Private Konfiguration und Laufzeitdaten bleiben bei Produktupdates
  erhalten; Neuinstallation, Update und Deinstallation sind unterscheidbare Abläufe.
- **REL-006 — V:** Das Remote-Repository bleibt zunächst privat. Commit, Push,
  öffentliche Freigabe und Release-Veröffentlichung benötigen die entsprechende
  Nutzerautorisierung.
- **REL-007 — A:** Lizenzwahl, Drittanbieterrechte, Patch-Attribution,
  Autorenmetadaten und veröffentlichte Assets werden vor öffentlicher Freigabe geklärt.
- **REL-008 — E:** Windows-Codesignierung, Linux-Paketformate und automatische
  Produktupdates sind zu entscheiden; daraus entstehen noch keine Zusagen
  für einen konkreten Vertriebskanal.

## 17 Qualität und Abnahme

- **QA-001 — V:** Vorhandene Kernfunktionen und deren Regressionstests bleiben
  erhalten oder werden bei bewussten Änderungen durch gleichwertige Abnahmen ersetzt.
- **QA-002 — A:** GUI-/Wizard-Abläufe bekommen überprüfbare Abnahmen für Erfolg,
  Ablehnung, Abbruch, Wiederholung, konkurrierende Änderungen und Fehlerzustände.
- **QA-003 — A:** Gemeinsame Adapterprüfungen decken ungültige Ersatzkonfiguration,
  Prozessbesitz, Spawn versus Readiness, Telemetrie-Ausfall, nicht unterstützte
  Funktionen und Restore-Ergebnisse ab.
- **QA-004 — A:** Linux- und Windows-CI prüfen gemeinsamen Code und
  plattformspezifische Implementierungen. Unix-only Tests werden nicht als
  Ersatz für fehlende Windows-Abnahme gezählt.
- **QA-005 — A:** Windows-Qualifikation enthält tatsächliche native Ausführung
  von GUI und Supervisor-/Control-Kern einschließlich GUI-/Installer- und
  Prozess-Lebenszyklusprüfungen. Eine reine Linux-Kernprüfung unter WSL oder
  Cross-Compilation allein genügt nicht. Zusätzliche externe Backendwege werden
  separat qualifiziert.
- **QA-006 — A:** Plattform-/Backendkombinationen werden erst nach entsprechendem
  realen Nachweis als qualifiziert bezeichnet. Synthetische Tests und GUI-Mocks
  beweisen keine native Modellkompatibilität oder GPU-Kapazität.
- **QA-007 — A:** Der öffentliche Testbestand verwendet synthetische Fixtures
  und enthält keine privaten Live-Mitschnitte oder Forschungsartefakte.
- **QA-008 — A:** Installation und Updates werden unter frischen und vorhandenen
  Nutzerdatenständen geprüft, einschließlich Fehler/Abbruch und Rollback.
- **QA-009 — A:** Ein fremder Nutzer kann den unterstützten Standardweg allein
  anhand der GUI und Dokumentation durchlaufen.
- **QA-010 — V:** Echte Modellstarts, GPU-Tests, Installationen am produktiven
  System und Änderungen am bestehenden Betrieb werden nicht als beiläufige
  Entwicklungsprüfung durchgeführt; sie benötigen die entsprechende Autorisierung.

### Ende zu Ende Abnahmen

| Abnahme | Muss demonstrieren |
| --- | --- |
| **ACC-01 Erstinstallation Linux** | Release installieren, GUI öffnen, Voraussetzungen erkennen, einen unterstützten Backendweg installieren, Modell registrieren, prüfen, ausdrücklich starten und erste Antwort erhalten |
| **ACC-02 Erstinstallation Windows** | Entsprechender Ablauf in einer nativen Windows-Anwendung mit mindestens einem qualifizierten lokalen Backendweg; keine verpflichtende Bedienung eines Linux-Terminals |
| **ACC-03 Bestehende Installation** | Bestehende Runtime und Gewichte übernehmen, ohne sie zu verschieben oder den laufenden Betrieb ungefragt zu unterbrechen |
| **ACC-04 Mehrbackend-Betrieb** | Zwei verschiedene unterstützte Backends mit mindestens zwei Modellen hinzufügen, beide Konfigurationen erhalten und den Wechsel bis zur korrekten Zielbereitschaft verfolgen |
| **ACC-05 Vollständige GUI-Konfiguration** | Alle im Release unterstützten Produktsettings bearbeiten und prüfen; Normalabläufe ohne Terminal oder manuelles Konfigurationseditieren |
| **ACC-06 Fehler und Abbruch** | Fehlende Voraussetzungen, falsche Artefakte, belegter Port, Installationsabbruch und Startfehler mit verständlichen Ergebnissen und Wiederaufnahme/Rückweg |
| **ACC-07 Besitz und Shutdown** | Eigene Prozesse/Ressourcen vollständig und kontrolliert freigeben; übernommene oder fremde Prozesse nicht ungefragt beenden |
| **ACC-08 Update und Rollback** | Vorhandene Einstellungen/Modelle erhalten; vorbereitete neue Version prüfen und bei geeignetem Rezept auf vorherigen Zustand zurückgehen |
| **ACC-09 Lease und Resume** | Ressourcen vergeben, Halter anzeigen, konkurrierende Modellaktionen korrekt behandeln und nach erfüllter Freigabebedingung nachvollziehbar wieder aufnehmen |
| **ACC-10 Hibernation** | Mit qualifiziertem Exporter sichern/schlafen/wiederherstellen; ohne Exporter die gewählte Cold-/Keep-loaded-Policy korrekt anzeigen und ausführen |
| **ACC-11 Dokumentation** | Erststart, Mehrbackend-Ablauf und Clientanbindung anhand der mitgelieferten Anleitungen tatsächlich durchführbar |
| **ACC-12 Öffentliche Freigabe** | Repo-/Artefaktprüfung auf private Inhalte; geklärte Lizenz/Attribution; veröffentlichte Supportmatrix passt zur nachgewiesenen Plattformqualifikation |

Die Bedingungen „soweit unterstützt“ oder „qualifiziert“ erlauben keine
pauschale Verschiebung verbindlicher Anforderungen. Der konkrete Releaseumfang
und Einschränkungen werden vor seiner Umsetzung festgelegt. Linux, Windows,
der GUI-Standardablauf und automatische Installation mindestens der als
unterstützt ausgewiesenen Backendwege bleiben verbindlich.

## 18 Empfohlene Reihenfolge

Diese Reihenfolge ist eine Empfehlung, kein bereits festgelegter Zeitplan.

1. **Anforderungen und Supportmatrix:** offene Entscheidungen, Windows-
   Backendwege, Releaseumfang und Abnahmen klären.
2. **Gemeinsame Plattform- und Produktinterfaces:** Prozessbesitz, lokale
   Kommunikation, Pfade, Installation und Konfiguration für Linux/Windows
   vorbereiten; bestehende Lebenszyklusgarantien sichern.
3. **GUI-Grundlage und ein vollständiger Backendweg:** Einrichtungsassistent,
   vorhandene Installation übernehmen, automatische Installation und erstes
   Modell auf beiden Zielplattformen Ende zu Ende abnehmen.
4. **Mehrbackend-Verwaltung und vollständige Konfiguration:** bestehende Adapter
   mit qualifizierten Rezepten, Modell-/Profilverwaltung, Diagnose und Steuerung
   über dieselben Interfaces ergänzen.
5. **Erhaltener Funktionsumfang:** GPU-Leases, Cache/Hibernation, Telemetrie und
   fortgeschrittene Einstellungen im GUI-/Plattformvertrag abnehmen.
6. **Distribution und Wartbarkeit:** Update/Rollback, Release-Artefakte,
   Dokumentation, Migration und gezielte Modulverbesserungen stabilisieren.
7. **Weitere Adapter und Plattformwege:** bestätigte Erweiterungen wie Ollama
   oder SGLang und zusätzliche Hardware aufnehmen.

Ein früherer Vorschlag, zuerst einen zuverlässigen llama.cpp-Einstieg zu bauen,
bleibt eine mögliche Umsetzungsreihenfolge. Er ist kein Beschluss, die übrigen
vorhandenen Adapter oder Windows aus dem Zielprodukt zu streichen.

## 19 Offene Entscheidungen

| ID | Entscheidung | Wann benötigt |
| --- | --- | --- |
| **DEC-01 — O** | GUI-Framework, Frontendstack, Integration mit bestehendem Rust-Kern | Vor GUI-/Packaging-Grundlage |
| **DEC-02 — O** | Windows-Versionen und CPU-Architekturen; Linux-Distributionen und Desktopumgebungen | Vor Plattformqualifikation |
| **DEC-03 — O** | Verpflichtende Hardwarewege: NVIDIA, CPU, AMD, Intel, ARM | Vor Installationsrezepten und Supportversprechen |
| **DEC-04 — O** | Welche bestehenden Backends auf Windows nativ bzw. über zusätzliche Wege qualifiziert werden | Vor jeweiligen Windows-Rezepten |
| **DEC-05 — O** | Zulässiger Umfang und Einrichtung von WSL2/Containern, falls benötigt | Vor Angebot dieser Wege im Assistenten |
| **DEC-06 — O** | Unterstützte Backendversionen, Bezugsquellen, Patches und Updatekanäle | Vor automatischer Installation |
| **DEC-07 — O** | Releasepakete, Signierung, Integritätsinformationen und Product-Update-Mechanik | Vor Distribution |
| **DEC-08 — O** | Persistentes Konfigurationsschema, Betriebssystempfade, Migration und Downgrade-Regeln | Vor Veröffentlichung geänderter Formate |
| **DEC-09 — O** | Mindestumfang des ersten freizugebenden Produkts, unter Erhalt der verbindlichen Linux-/Windows-/GUI-Anforderungen | Vor einem Releaseplan |
| **DEC-10 — O** | Modellquellen, optionale Downloads, Zugangsdaten und Modellvorbereitung | Vor entsprechenden Produktfeatures |
| **DEC-11 — O** | Sprachen, Gestaltung und konkrete Bedienung der GUI | Vor UI-Abnahme |
| **DEC-12 — O** | Produktlizenz, externe Attribution und öffentlicher Freigabeprozess | Vor öffentlichem Repo/Release |
| **DEC-13 — O** | Priorität und verbindlicher Umfang zusätzlicher Adapter wie Ollama und SGLang | Vor deren Umsetzung |
| **DEC-14 — O** | Leistungs-/Energieintegration und gleichwertige Prozessschutzmechanismen unter Windows | Vor Freigabe dieser Plattformfunktionen |

## 20 Vorläufig nachrangige Erweiterungen

Die folgenden Punkte sind nicht als verbindlicher Erstumfang beschlossen:
macOS, MehrGPU-/Clusterbetrieb, Cloud-Inferenzplattform, eigene Chatoberfläche,
Trainingsplattform, eigene Quantisierungsverfahren, öffentlicher Modellstore,
dynamisch geladene fremde Plugins und automatische Veröffentlichung privater
Benchmarks. Sie werden bei Bedarf als neue Anforderungen bewertet.

## 21 Änderung und Bezug zur vorhandenen Dokumentation

Neue Entscheidungen werden in dieser Datei ergänzt und betroffene
Anforderungs-/Abnahme-IDs benannt. Große technische Entscheidungen können
zusätzlich als Architekturentscheidung dokumentiert werden. Diese Datei bleibt
die Anforderungsbasis; Statusänderungen brauchen passende Nachweise.

Vorhandene Verträge und Ausgangsdokumentation:

- [Produktübersicht](../README.md)
- [Konfiguration](configuration.md)
- [Betrieb und Lebenszyklus](operation.md)
- [Control-Interface](control-api.md)
- [Cache und Hibernation](hibernation.md)
- [Entwicklung und Freigabe](development.md)
- [Backend-Beispiele](../examples/README.md)
- [Externe Kompatibilitätspatches](../patches/README.md)

Die vorhandenen Anleitungen beschreiben den heutigen Stand. Dieser
Anforderungstext benennt die noch zu bauenden GUI-, Installations- und
Windows-Funktionen und ersetzt keine Qualifikation durch einen geplanten Ablauf.
