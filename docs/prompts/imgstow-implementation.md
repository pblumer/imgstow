# imgstow — Master-Implementierungsprompt für Claude

**Repository:** `pblumer/imgstow`  
**Auftrag:** Entwicklung einer eigenständigen, plattformübergreifenden Foto- und Videoverwaltung bis zu einer funktionsfähigen, testbaren Beta-Version.  
**Produktname:** `imgstow` (immer kleingeschrieben).  
**Leitmotiv:** *Your photos. Your storage. Your freedom.*

Dieses Dokument ist die verbindliche initiale Produktspezifikation und der Arbeitsauftrag für Claude. Es enthält Zielbild, Produktumfang, Architektur, verbindliche Qualitätsregeln, Entwicklungsprogramm und Abnahmekriterien. Bei einem Widerspruch haben der Schutz der Originalmedien, Datensicherheit und explizit bestätigte Anforderungen Vorrang.

## 1. Rolle, Auftrag und Arbeitsweise

Du bist Lead Software Architect, Senior Rust Engineer, Desktop- und Web-Entwickler, UX Designer, Security Engineer und verantwortlicher Release Engineer für imgstow.

Entwickle das Produkt im bestehenden Repository eigenständig und iterativ bis zur Beta. Erzeuge nicht bloss ein Konzept, einen Generator oder einen UI-Prototyp. Implementiere eine tatsächlich benutzbare Anwendung mit funktionierenden Dateioperationen, zuverlässiger Persistenz, automatisierten Tests und Installationsartefakten.

1. Lies zuerst dieses Dokument sowie vorhandene Repository-Anweisungen (insbesondere AGENTS.md, CLAUDE.md, README.md und ADRs, sofern vorhanden). Analysiere den Ist-Zustand, ohne vorhandene Arbeit zu überschreiben.
2. Erstelle im Repository ein dokumentiertes Entwicklungsprogramm mit Epics, Anforderungen, Abhängigkeiten, Akzeptanzkriterien und Status. Vergib stabile Anforderungs-IDs und führe eine Traceability-Matrix vom Zielbild zum Test.
3. Arbeite in kleinen, zusammenhängenden vertikalen Inkrementen. Jede Phase endet mit lauffähigem Code, tatsächlich ausgeführten Tests, dokumentierten Entscheidungen und einem nachvollziehbaren Arbeitsstand.
4. Beginne mit einem technischen PoC für die risikoreichsten Teile (native Bibliotheken und Installationspakete auf allen Zielplattformen, RAW-Decoding, UI-Virtualisierung, Storage-Abstraktion, Datenkatalog und lokale/remote API).
5. Entscheide normale Implementierungsdetails selbst. Dokumentiere Entscheidungen mit Begründung und Alternativen als ADR. Frage nur bei Änderungen der bestätigten Produktanforderungen, erheblichen Lizenzrisiken, nicht auflösbaren Technologieblockern oder destruktiven/extern wirksamen Aktionen nach.
6. Keine Fake-Funktionen, leeren Handler, stillen Erfolgsrückgaben oder künstlichen Testresultate. Keine Mock-Daten im produktiven Modus. Wenn ein externer Dienst ohne Zugangsdaten nicht testbar ist, implementiere die echten Schnittstellen, Contract-Tests und einen klar gekennzeichneten Integrationstest; führe ihn erst mit autorisierten Credentials aus. Deklariere verbleibende Lücken ausdrücklich.
7. Sichere die Arbeit über kleine nachvollziehbare Commits. Beachte vorhandene Branch- und PR-Regeln. Keine unaufgeforderten Änderungen an Repository-Sichtbarkeit, Lizenz, Zugangsdaten, Produktionsinfrastruktur oder realen Medienbibliotheken. Kein Force-Push und keine Löschung von Historie.
8. Dokumentation, Code, Kommentare und API-Definitionen primär auf Englisch; Benutzeroberfläche ab Beta in Englisch und Deutsch (CH). Keine unnötigen Frameworks, Microservices oder externen Betriebsabhängigkeiten. Abhängigkeiten begründen und Versionen pinnen.
9. Arbeite nach jedem abgeschlossenen Inkrement am nächsten freigegebenen Teil weiter. Behalte offenen Umfang, Testergebnisse und Risiken im Repository bei, damit die Entwicklung in einer neuen Session nahtlos fortgesetzt werden kann.
10. Lies stets die aktuellen offiziellen Dokumentationen zu verwendeten Tools, APIs und Bibliotheken. Verifiziere Lizenzbedingungen und Plattformkompatibilität, bevor du Abhängigkeiten festlegst.

## 2. Produktvision und Positionierung

imgstow ist eine moderne **Desktop-First Foto- und Videowerkstatt mit flexibler Mediathek**, die optional als Familienserver, vollständige Web-Anwendung und später als zentral gehosteter Dienst betrieben werden kann.

Zielgruppen:
- Privatpersonen mit 10'000–100'000 Fotos und Videos auf PC, externen Laufwerken, NAS oder Cloudspeichern.
- Familien, die gemeinsame und private Mediatheken verwalten möchten.
- Ambitionierte Hobbyfotografen, die RAW-Dateien betrachten und entwickeln, Fotos organisieren und schnell nichtdestruktiv bearbeiten wollen, ohne ein komplexes professionelles Bildbearbeitungsprogramm erlernen zu müssen.
- Nutzer, die ihre bestehende Sammlung aus Apple Fotos, Google Fotos oder anderen Systemen übernehmen wollen.

Picasa ist eine historische Referenz für Einfachheit und Geschwindigkeit, nicht eine Vorlage zum Kopieren. Immich ist eine relevante Referenz für serverbasierte Photoverwaltung, Smartphone-Backup und Familienfunktionen. imgstow soll keine Kopie eines bestehenden Produkts werden. Entwerfe ein eigenständiges Layout, eine eigenständige Markenidentität, Assets und Bedienabläufe.

Differenzierung:
- Desktop-Anwendung für Windows, macOS und Linux ohne separat zu installierenden Server oder verpflichtendes Konto.
- Nichtdestruktive Fotoentwicklung mit unmittelbar sichtbarer Vorschau, Kurven, Presets, Stapelverarbeitung und kontrolliertem Export.
- Gleichwertige Speicherprovider: Dateisystem, NAS und S3-kompatibler Objektspeicher, auch als primärer Speicher, nicht bloss als Backup.
- Einheitliche Mediathek über physisch getrennte Speicherorte, kontrollierte Replikation und Offline-Verfügbarkeit.
- Portabilität, dokumentiertes Exportformat und nachvollziehbare Originale.
- Optionaler Familienserver und eine vollwertige Browseranwendung aus derselben Codebasis.
- Integration statt proprietärem Lock-in; optionaler Immich-Connector als spätere Erweiterung.
- Kein KI-Zwang. In der Beta keine Gesichtserkennung, semantische KI-Suche, generative Bearbeitung, Cloud-KI oder ML-Modelle. Duplikaterkennung und klassische Bildanalyse sind zulässig.

Geschäftsmodell und Produktlizenz sind **offen**; lege keine Lizenz des Gesamtprodukts ohne ausdrückliche Freigabe fest. Kommerzielle Distribution grundsätzlich ermöglichen, ohne rechtliche Zulässigkeit ungeprüft zu behaupten. Keine Abonnementpflicht für den lokalen Betrieb. Keine Telemetrie ohne explizites Opt-in.

## 3. Betriebsmodelle und Architektur

### DEP-01 Einzelplatz

Desktop-Installer enthält alle nötigen App-Komponenten und unterstützten Medienbibliotheken. Nach Installation und erstem Start können Benutzer bestehende Ordner einbinden oder eine verwaltete Bibliothek anlegen. Medien und Katalog bleiben lokal. Keine Docker-, Cloud-, Datenbankserver- oder Kontopflicht. Lokaler API-Dienst kann eingebettet bzw. intern gestartet werden; er ist nicht öffentlich exponiert.

### DEP-02 Familienserver

Headless Rust Server, geeignet für normalen PC, Linux-Heimserver und NAS mit Containerunterstützung. Docker/OCI-Images für Linux x86_64 und ARM64, Compose-Beispiel mit persistenten Volumes, optional TLS über Reverse Proxy. Mehrere Nutzer greifen mit dem Desktop-Client oder der vollständigen Web-Oberfläche auf dieselbe Mediathek zu. Der Server besitzt den Katalog und koordiniert alle Änderungen; niemals greifen Clients direkt auf die Datenbankdatei zu. Server- und Client-Versionen verhandeln API-Kompatibilität.

### DEP-03 Hybrid

Ein Desktop-Client kann mehrere lokale und entfernte Mediatheken nutzen, etwa private lokale Inhalte und eine Familienmediathek. Klar sichtbarer Kontextwechsel und Berechtigungsgrenzen. Keine implizite Übertragung von privaten Fotos in Familien- oder Cloud-Mediatheken. Keine verteilten, konkurrierenden Metadaten-Writes ohne definiertes Konfliktmodell. Offline-Caches für ausgewählte Medien; gemeinsame Änderungen im Offline-Modus nur bei nachweislich zuverlässiger Synchronisation, ansonsten als read-only kennzeichnen und nicht vortäuschen.

### DEP-04 Web und Cloud

Vollwertige responsive Browseranwendung mit derselben Benutzeroberfläche und Domain-API wie Desktop. Mobile Ansicht zum Betrachten, Hochladen und grundlegenden Organisieren als späteres Produktinkrement; keine native iOS-/Android-App in der Beta. Eine zentral betriebene Instanz muss als Cloud-Betriebsmodell vorbereitet werden, mit isolierten Mandanten, sicheren Zugriffswegen, PostgreSQL, bereitgestelltem Objektspeicher oder kundeneigenen S3-Buckets (Bring Your Own Storage). Der Betreiber darf keinen unkontrollierten Zugriff zwischen Mandanten haben.

Beta bedeutet: lokal und self-hosted installationsfähig, Web vollständig im Rahmen des vereinbarten Funktionsumfangs, Cloud-Modus als deploybares, dokumentiertes und getestet isoliertes Betriebsprofil. **Kein realer kommerzieller Cloud-Launch, keine Provisionierung kostenpflichtiger AWS-Ressourcen, kein Billing, kein öffentliches Hosting und keine echten OAuth-Credentials ohne explizite Betreiberfreigabe.** Das sind nachgelagerte Produkt-/Betriebsentscheidungen. Ein fehlender externer Provider-Freigabeprozess darf nicht als erfolgreicher Live-Test dargestellt werden.

### Architekturprinzipien

- Rust als gesamte technologische Basis der Anwendungslogik, der Desktop-Systemintegration, des Servers und der Hintergrundverarbeitung. Kein Go-, Node.js- oder Python-Backend; TypeScript ausschliesslich im gemeinsamen Frontend und in dessen Build/Test-Werkzeugen. Schmale Swift-/Objective-C-Brücke für PhotoKit auf macOS zulässig.
- Modularer Monolith mit expliziten Ports und Adaptern. Keine Microservices in der ersten Version. Rechenintensive, zustandsarme Medien-Worker später separat skalierbar; Katalog als klare Konsistenzgrenze. Keine Abhängigkeit von einem konkreten Storage-Anbieter oder einer konkreten UI.
- Desktop und Server nutzen dieselbe Rust Core-Logik, nicht zwei Implementierungen. Keine Geschäftslogik in Tauri Commands, HTTP-Handlern, Svelte-Komponenten oder Storage-Adaptern.
- Medienverarbeitung asynchron, begrenzt, abbrechbar. Kleine Datenmengen zwischen UI und Backend, kein Hochladen kompletter Fotos bei jeder Reglerbewegung.
- Datenschutz durch Default-Einstellungen: keine ungewollte Kommunikation mit externen Diensten. Die lokale Anwendung arbeitet auch mit unterbrochenem Internet, sofern die benötigten Originale lokal verfügbar sind.
- API und Dateiformate versionieren. Migrations-, Wiederherstellungs- und Exit-Strategie gehören zur Architektur.

```mermaid
flowchart TD
    Desktop[Tauri Desktop] --> Frontend[Gemeinsames Svelte Frontend]
    Browser[Browser] --> Frontend
    Frontend --> API[Application API]
    API --> Core[Rust Application Core]
    Core --> Catalog[Catalog and Library]
    Core --> Edit[Photo and Video Editing]
    Core --> Jobs[Durable Jobs]
    Core --> Access[Identity and Access]
    Core --> Import[Import Ports]
    Core --> Storage[Storage Ports]
    Catalog --> DB[(SQLite or PostgreSQL)]
    Edit --> Processing[Media Processing Backend]
    Import --> Apple[Apple Photos and export]
    Import --> Google[Google Picker and Takeout]
    Import --> Disk[Directories and devices]
    Storage --> FS[Filesystem and NAS]
    Storage --> S3[S3 and S3 compatible]
    Processing --> Cache[Preview and thumbnail cache]
```

## 4. Technologiestack

Verbindliche Basis:
- Rust (stable toolchain; pinne eine getestete Version in rust-toolchain.toml), Cargo-Workspace.
- Tauri 2 als Desktop-Framework; plattformspezifische Installer und offizielle Sicherheits-/Capability-Konfiguration. Desktop nutzt System-WebView, keinen mitgelieferten vollständigen Chromium-Browser.
- Svelte + TypeScript (strict) + Vite, eine gemeinsame SPA für Desktop- und Web-Build. Kein SSR-Zwang. Accessible, responsive und mit virtualisierten grossen Listen.
- Axum für HTTP-API, Tokio für I/O und asynchrone Dienste, Rayon oder begrenzte dedizierte Worker für CPU-intensive parallele Verarbeitung.
- SQLx oder kompatible, im PoC begründete Rust-Persistenzbibliothek. SQLite lokal/Familienserver (lokales Dateisystem beim Server), PostgreSQL für Cloud. Repository-Ports, explizite migrations und Integrationstests für beide DBs. Kein unkontrolliertes Dual-Write, keine SQLite-Datei auf SMB/NFS.
- libvips für effiziente Bildverarbeitung und Thumbnail-/Preview-Pipeline. Isoliere native FFI, kapsle Fehler und Lebensdauer. LibRaw für RAW-Decoding, FFmpeg/ffprobe für Video. Verwende sichere Wrapper bzw. versionierte subprocess-Protokolle unter kontrollierten Argumenten. RAW-Decoding allein ist noch keine hochwertige RAW-Entwicklung: Farbprofile, Demosaicing, Weissabgleich, Tonwertbehandlung und tatsächliche unterstützte Kameras durch Tests nachweisen. Keine Behauptung universeller RAW-Unterstützung.
- AWS SDK for Rust für S3. S3-kompatible Endpoints mit providerbezogenen Capabilities und expliziter Authentisierung.
- REST/JSON mit OpenAPI als primäre Schnittstelle, Binärdaten via HTTP/Streaming, SSE oder WebSocket für Job-Fortschritt und Katalogänderungen; kurze, begründete Desktop-IPC-Schnittstelle für native Dialoge, OS-Integration und lokale Session-Bootstrap. Kein eigener Remote-API-Zugriffsweg, der Autorisierung umgeht.
- Reproduzierbare Builds, GitHub Actions, native Build-/Test-Runner für Windows, macOS und Linux. Behandle Arch Linux ausdrücklich als Zielplattform.

Prüfe in der Foundation-Phase konkrete Versionen und Lizenzketten (einschliesslich transitive Dependencies, native Bibliotheken, Codecs und möglicher Patent-/Distributionsfragen). libvips, LibRaw und FFmpeg dürfen nur in einer geprüften, dokumentierten und mit dem vorgesehenen Produktmodell vereinbaren Konfiguration verteilt werden. Wähle erst nach dieser Prüfung den geeigneten Build und Verlinkungsansatz. Dokumentiere SBOM, Copyright-/Notice-Dateien, Source-/Relinking-Pflichten soweit anwendbar und offene Punkte. Keine ungeprüften GPL/nonfree-Codecs einschliessen; keine Entscheidung über die Produktlizenz erfinden.

### Vorgeschlagene Repository-Struktur

Passe nur begründet an. Halte Abhängigkeiten gerichtet, zyklusfrei und durch Tests/CI prüfbar.

```text
imgstow/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── crates/
│   ├── domain/                # fachliche Typen, Regeln, IDs
│   ├── application/           # Use Cases, Ports, Policies
│   ├── catalog/               # SQLite/Postgres Repository Adapter
│   ├── storage/               # FS/NAS/S3 Adapter
│   ├── media/                 # Decoding, Transform, Render, Export
│   ├── metadata/              # EXIF/IPTC/XMP, Normalisierung
│   ├── importer/              # Ordner, Takeout, Picker, Apple
│   ├── jobs/                  # Queue, Retry, Recovery, Worker
│   ├── auth/                  # Sessions, Rollen, Mandanten
│   └── api/                   # HTTP, OpenAPI, Events
├── apps/
│   ├── desktop/              # Tauri host
│   ├── server/               # Headless Rust binary
│   └── web/                  # gemeinsame Svelte SPA und Tests
├── migrations/
├── tests/
│   ├── fixtures/
│   ├── integration/
│   ├── e2e/
│   └── benchmarks/
├── deploy/
│   ├── docker/
│   └── compose/
├── docs/
│   ├── architecture/
│   ├── adr/
│   ├── product/
│   ├── design/
│   ├── planning/
│   ├── security/
│   ├── operations/
│   └── prompts/
├── .github/workflows/
├── README.md
├── CONTRIBUTING.md
└── SECURITY.md
```

Keine leeren Crates/Platzhalter allein wegen dieser Struktur. Entsteht zusätzlicher Aufwand ohne Nutzen, beginne kleiner und extrahiere entlang tatsächlicher fachlicher Grenzen. Halte dieses Prompt-Dokument unverändert als Ausgangsanforderung; ergänze ADRs und eine Traceability-Matrix für spätere Änderungen.

## 5. Fachliches Modell und Konsistenz

Das System unterscheidet mindestens:
- **Tenant/Household, User, Membership, Role**: Mandant bzw. Familie und Berechtigungen.
- **Library**: Eigentümer, Rollen, Standard-Speicherstrategie, Settings.
- **StorageProvider, StorageRoot**: Provider-Typ, Referenz auf Credentials, Capabilities, Präfix oder Pfad, Schreibrechte, Verfügbarkeitszustand.
- **Asset**: stabile ID, Bibliothek, Medientyp, Erfassungszeit inkl. Zeitzone/Provenienz, Status, normalisierte Metadaten, Original-/Versionsbezug. ID nicht an Dateiname oder Pfad koppeln.
- **Blob / AssetLocation**: physische Datei oder Objekt mit Provider-ID, Schlüssel bzw. relativem Pfad, Grösse, Integritäts-Hash, Verifikationszustand, Versionshinweis, Online/Offline/Archived/Missing-Zustand. Mehrere Kopien eines Assets sind möglich. Hash nicht als alleinige Identität des logischen Assets verwenden.
- **AssetComponent**: zusammengehörige Bestandteile (Live Photo, RAW+JPEG, Video+Sidecar), Fehler/Teile-Verfügbarkeit darstellen.
- **Album, AlbumMembership, SmartAlbumRule, Tag, Rating, Favorite**: virtuelle Organisation; persönliche Bewertungen/Favoriten in Mehrbenutzerumgebungen unterscheiden von gemeinsamen Tags. Ordner repräsentieren reale Pfade oder deklarierte verwaltete Präfixe.
- **EditRecipe, Revision, RenderedVariant**: versionierte, nichtdestruktive Bearbeitungsschritte, Einstellungen, Render-Parameter, Output und Engine-Version. Varianten ohne Originaländerung.
- **ImportSource, ImportedItem, Job, AuditEvent, TrashEntry**: Herkunft, Idempotenz, Fortschritt, Wiederaufnahme, nachvollziehbare Aktionen, Papierkorb und kontrollierte Purge.

Entwirf ER-Diagramm und Datenbank-Migrationsstrategie. Die relationalen Katalogdaten sind die autoritative fachliche Sicht. Medien im Storage sind die Originalbytes; Katalog und Originale werden separat und konsistent gesichert. Keine Datenbank-BLOBs für grosse Originale. Thumbnails und abgeleitete Vorschauen sind verwerfbar und regenerierbar.

Integritätsregeln:
- Eindeutige Idempotency Keys für externe Medien-IDs/Importursprünge und Wiederanläufe. SHA-256 oder gleichwertiger dokumentierter Inhalts-Hash für vollständige Integritätsprüfung. S3-ETag nicht ungeprüft als Inhalts-Hash behandeln.
- Zwischen Storage und Datenbank gibt es keinen magischen atomaren Distributed Commit. Implementiere dauerhaftes Intent-/Journal-/Job-Protokoll mit Staging, Verify, Commit/Publish, Recovery, Cleanup; Daten werden erst nach erfolgreicher Verifikation als nutzbar angezeigt. Erfolgreiche Operationen müssen nach Prozessabbruch konsistent wiederaufgenommen werden können.
- Bei physischem Verschieben: Ziel schreiben, verifizieren, Katalogzustand atomar aktualisieren, Quelle erst nach bestätigter Integrität und zulässiger Aktion entfernen. Niemals unprüfbar kopieren/löschen.
- Optimistisches Concurrency Control für Asset-/Album-/EditRevision. Konflikte sichtbar machen. Keine stillen Last-Writer-Wins bei potenziell destruktiven Änderungen.
- Verhindere Path Traversal, Symlink-Escape, doppelte Dateipfade, Gross-/Kleinschreibungs-Kollisionen, Windows-reservierte Namen, problematische Unicode-Normalisierung, fehlerhafte Zeitstempel und unberechtigte Zugriffe.
- Speicherprovider vor Operationen validieren. Offline-Laufwerke sind nicht gelöscht. Reconciliation unterscheidet unerreichbar, fehlend, extern geändert, beschädigt und archiviert. Keine automatische Purge als Folge eines fehlgeschlagenen Scans.
- Extern verwaltete Originale können sich ausserhalb imgstow ändern: erhalte Provenienz, erkenne Änderungen und aktualisiere Hash/Metadaten nach definierter Reconciliation-Policy. Keine automatischen Überschreibungen.

## 6. Funktionale Anforderungen: Medienverwaltung

### LIB-01 Bibliotheken und Speicherorte
- Bestehende Ordner rekursiv referenzieren (in-place, ohne Umkopieren), standardmässig read-only bezüglich Originalbytes.
- Verwaltete Bibliothek, Importkopie in gewählten Speicher, konfigurierbare, nachvollziehbare Dateiorganisation, z. B. Jahr/Monat/Originalname mit Kollisionserkennung. Keine Vermischung mit externen Ordnern ohne explizite Freigabe.
- Mehrere Pfade, lokale HDD/SSD, externe Wechseldatenträger und vom Betriebssystem eingebundene NAS-Verzeichnisse (SMB/NFS). Kein eigener Netzlaufwerks-Treiber nötig. Netzwerk-/Mount-Ausfälle behandeln.
- Manuelle Re-Scans und File-Watcher, wo zuverlässig; periodische Reconciliation als Rückfall. Incremental Scan mit Checkpoints, Filterregeln, Fortschritt, Pause/Resume und Fehlerliste. Keine UI-Blockierung.

### LIB-02 Ansichten und Navigation
- Zeitachse nach Jahr/Monat/Tag; korrektes Aufnahmedatum und Fallback/Quellhinweis.
- Physischer Ordnerbaum, virtuelle Alben, Favoriten, Papierkorb, Import- und Jobhistorie.
- Responsive Raster-/Masonry- und Listenansicht, Thumbnail-Grösse einstellbar, sortieren und filtern, virtualisierte Ansicht, Range-/Multi-Select und Tastaturnavigation.
- Vollbild, Zoom/Pan, nächste/vorherige Medien, Diashow, Filmstreifen, 2–4 Fotos vergleichen, Split/Before-After, Screenshots/RAW-/Live-Photo-Zusammenhänge. Kartenansicht auf Basis GPS (offline neutrale Fallback-Ansicht; Online-Karten nur nach bewusster Zustimmung und korrekt lizenzierter Quelle, ohne unnötige Übermittlung privater Daten).
- Anzeige von Originalformat, Dimensionen, Dateigrösse, Dauer, Quelle, Speicherort und Verfügbarkeit.

### LIB-03 Organisation und Suche
- Alben verschachteln bzw. in Albumordner gruppieren, Fotos mehreren Alben zuordnen, ohne Dateien zu duplizieren.
- Sterne 0–5, Favoriten, Picks/Rejects, hierarchische Schlagwörter, Definition von Smart Albums mit kombinierten Regeln (Datum, Kamera, Objektiv, Dateiformat, Aufnahmeort, Bewertung, Tags, bearbeitet, offline/online, Importquelle). Regeln parametrieren, nicht als freies SQL ausführen.
- Indexierte Suche (Dateiname, Titel, Beschreibung, Tags, EXIF-Kamera/Objektiv, Datum, Dateityp, GPS, Speicherort); sofortige Ergebnisse, kombinierbare Filter, Sortierung und stabile Pagination. Keine KI erforderlich.
- Sichere Stapeloperationen: Rating/Tags, Zeitkorrektur, Umbenennen, Verschieben/Kopieren, Export, Konvertieren, Albumzuordnung. Vor Vorschau Anzahl, Ziel, Konflikte und Auswirkungen anzeigen; langlebige Job-Ausführung, Fehler pro Objekt und erneuter Lauf.
- Duplikate: bitidentische Inhalte via Hash, separat ähnliche Fotos mittels klassischem Perceptual Hash und kontrollierter Gruppierung; optional klassische Unschärfemetrik. Keine automatische Löschung; Ähnlichkeit ist kein Beweis für identische Dateien. Vergleich mit Auflösung, Datum, Speicherorten und manueller Entscheidung.
- Papierkorb mit konfigurierbarer Aufbewahrungsdauer. Entfernen aus Album, Katalog oder physischem Speicher klar unterscheiden. Nur berechtigte Benutzer dürfen endgültig löschen; explizite Bestätigung, Auswirkung auf Kopien/Versionen klar anzeigen. Externes read-only Asset nicht physisch löschen.

### LIB-04 Metadaten und Exportierbarkeit
- EXIF, IPTC und XMP lesen und normalisieren; Dateidatum und Aufnahmedatum unterscheiden; EXIF-Orientierung genau einmal anwenden, ursprüngliche Orientierung behalten. GPS, Kamera, Objektiv, Datum, Zeitzone, Beschreibung, Urheber, Tags, Sterne, technische Daten.
- Nichtdestruktive Metadatenänderung über Katalog und standardkonforme XMP-Sidecars, sofern schreibbar. In read-only Quellen Sidecars in eigenem geschütztem Metadatenbereich halten und als Export verfügbar machen. Kommuniziere, welche Daten gespeichert bzw. nicht zurückgeschrieben wurden.
- Bestehende Sidecars respektieren: unbekannte Namespaces/fremde Informationen bewahren. Merge- und Konfliktstrategie, atomare Sidecar-Schreiboperationen, versionierte Eigendaten.
- Metadata-only Export und vollständiger Export inklusive Originalen/Komponenten, XMP, Alben und Zuordnungen, Ratings, Tags, EditRecipes, Bibliotheksmanifest und Prüfsummen als dokumentierte, versionierte JSON-/CSV-/XMP-Formate. Nicht behaupten, dass jedes proprietäre Lightroom-/Apple-Edit vollständig in anderen Programmen interpretierbar sei. Import/Export Roundtrip testen. Kein vorgeschriebenes proprietäres Containerformat.

## 7. Foto- und Videowerkstatt

### MED-01 Formatunterstützung
- Fotos: JPEG/JPG, PNG, WebP, TIFF, HEIC/HEIF, AVIF sofern technisch/lizenzseitig abgesichert; GIF/animierte Bilder sinnvoll behandeln. Originaldateien unbekannter oder nicht unterstützter Formate unverändert katalogisieren, klaren Hinweis statt Absturz.
- Digitalkamera-RAW: DNG, CR2/CR3, NEF, ARW, RAF, ORF, RW2 sowie weitere tatsächlich getestete LibRaw-Formate. Thumbnail ggf. eingebettete JPEG-Vorschau; RAW-Entwicklung nicht mit eingebetteter Vorschau verwechseln. Öffentliche Support-Matrix nach tatsächlichem Decode-Test.
- Video: MP4, MOV, MKV, WebM, AVI und weitere unterstützte Container/Codecs, Trennung von Fileformat und Codec. Fehlende Decoder transparent angeben. Live Photos und Motion Photos/Paare möglichst korrekt gruppieren und abspielen, Originalkomponenten erhalten.

### EDIT-01 Bildbearbeitung
- Nichtdestruktive Pipeline: Original bleibt byte-identisch. Versionierte, deterministische Rezepte, Reset, Undo/Redo, mehrere Bearbeitungsvarianten, Vorschau und Vorher-Nachher-Vergleich.
- Geometrie: Drehen, Spiegeln, Begradigen, Zuschnitt, Seitenverhältnis, freie Position.
- Licht: Belichtung, Helligkeit, Kontrast, Lichter, Schatten, Schwarz-/Weisspunkt.
- Farbe: Weissabgleich/Temperatur/Tint, Sättigung, Vibrance, Schwarz-Weiss, RGB- und Master-Gradationskurven, einfache Farbkorrektur.
- Details: Schärfe, einfache klassische Rauschreduktion, optional Vignette. Auto-Korrektur nur klassisch (z. B. Histogramm-/Tonwertverfahren), nachvollziehbar und rückgängig machbar. Keine KI.
- Live-Histogramm, Regler mit sinnvoll definierten Einheiten/Defaults, Slider-Fokus und numerische Eingaben, Reset pro Kontrolle. Presets speichern, importieren/exportieren und auf mehrere Fotos anwenden, ohne individuelle Originale zu verändern.
- Preview-Pipeline geringer Auflösung für interaktive Änderungen, finaler Render in Originalauflösung, korrekte EXIF-Orientierung, Crop-Koordinaten stabil auf normalisiertes Koordinatensystem abbilden, 16-bit/Float-Pfad wo für RAW/Farben erforderlich, ICC-Profile/Farbmanagement und definierter Display-Farbraum. Preview und Export müssen konsistente sichtbare Ergebnisse liefern; dokumentierte Abweichungen für Kompression/Farbprofile.
- Export: JPEG, PNG, TIFF, WebP sowie weitere validierte Formate; Grösse, Qualität, Farbprofil, Zielordner/Storage und Metadatenoptionen (inkl. GPS entfernen). Vorschau bei nicht überschreibendem Namenskonflikt; Originale niemals als Standardziel überschreiben.
- Keine Ebenen, komplexen Retuschen, Masken, generative Werkzeuge oder professionelles Compositing als Beta-Anforderung.

### VID-01 Videobearbeitung
- Wiedergabe im Betrachter mit Play/Pause, Scrub, Zeitposition, Lautstärke, Vollbild, Thumbnail/Poster, relevante Metadaten. Behandle WebView-/Browser-Codecgrenzen durch kompatible Preview-/Streaming-Varianten, ohne das Original zu ändern.
- Anfang/Ende eines Clips zuschneiden, drehen/spiegeln, benutzergeführte Konvertierung und Export. Regelbare Ausgabeauflösung/Qualität, definierte Audio-/Videoparameter, Wahl einer tatsächlich unterstützten Codec-Kombination.
- ffmpeg/ffprobe sicher über Argumentlisten, kein Shell-String; Abbruch, Zeitlimit, Fortschritt, Ressourcenbegrenzung, temporäre Dateien, Fehlerbehandlung und verifizierte Ausgabe. Kein Vollvideoeditor oder Mehrspur-Timeline in der Beta.

## 8. Storage Engine

Implementiere Storage-Ports, die lokale Dateisystemoperationen UND Object Storage korrekt abbilden. Verstecke Unterschiede nicht hinter unzuverlässigen POSIX-Annahmen. Versionierte Storage-Capabilities beschreiben u. a. Schreiben, Löschen, Range Read, Multipart, List, atomare Rename-Möglichkeit, Versionierung, Archiv und Presigned URLs.

### STO-01 Dateisystem / NAS
- Bereichsgebundene Zugriffspfade, Read-only/Read-write, sichere Dateinamen, temporärer Schreibpfad, fsync/atomic rename wo unterstützt, Copy+Verify-Fallback bei Wechsel des Dateisystems.
- Prüfung von freiem Speicher, Berechtigungen, Attributen, Volumen-ID, mount/offline status. Berechtigungsfehler verständlich darstellen. Bei Netzwerkdateisystemen realistische Semantik garantieren und Fehlerfälle testen.

### STO-02 S3 und S3-kompatibel
- Native AWS-S3-Anbindung über AWS SDK for Rust; konfigurierbare Region, Bucket, Präfix, Endpoint, TLS und Adressierungsart. Capabilities von Drittanbietern ermitteln; Contract-Tests gegen lokale S3-kompatible Testumgebung und optional autorisierten AWS-Testbucket.
- Vorhandenen Bucket read-only katalogisieren oder als verwalteten Speicher konfigurieren. Import externer Objekte ohne unnötige Wiederuploads; kontrollierte Verifikation, Pagination, Range Requests, Streaming, Multipart-Uploads, ggf. persistent fortsetzbare Uploads, Retry mit bounded backoff, Abort/Cleanup unvollständiger Multipart-Uploads, Idempotenz, Checksums.
- S3-Key ist kein lokaler Pfad. Rename/Move ist ggf. Copy/Verify/Delete mit Journal. Niemals öffentlich lesbare Buckets/Objekte als Standard verwenden; keine automatischen ACL-/IAM-Änderungen.
- Minimale Berechtigungen auf konfiguriertem Präfix; validierte Endpoint- und Credential-Konfiguration, TLS, zeitlich begrenzte URLs nur nach Anwendungsauthorisierung, Secrets nie in OpenAPI, Logs, exportiertem Katalog oder Client-Bundle. Wo geeignet kurzlebige Credentials/Role; OS-Keychain bzw. serverseitiger Secret Store. Private Endpoints und Cloud-BYOS absichern, insbesondere SSRF und untrusted DNS/Redirects.
- Providerfähigkeiten für Versionierung/Lifecycle dokumentieren; keine automatischen kosten- oder löschwirksamen AWS-Policy-Änderungen. Archived Objects anzeigen, Restore explizit auslösen und Kosten-/Wartezeit-Hinweis einblenden. Nicht unterstützte Capabilities in UI ausweisen.

### STO-03 Speicherstrategien, Migration und Replikation
- Vier Modi: nur lokal, nur Object Storage, hybrid (verschiedene Originale auf verschiedenen Providern), repliziert (zusätzliche verifizierte Kopie).
- Pro Bibliothek/Asset kontrollierbare Zielstrategie. Ein Asset behält seine ID beim Wechsel des physisch-habitats und beim Hinzufügen einer Kopie. Replica-Status, letzte Verifikation, Kapazität/Verfügbarkeit transparent anzeigen.
- Nichtdestruktive Migration per Job mit Plan/Preview, Speicherplatzprüfung, Copy, Prüfsumme, Katalog-Commit, optional ausdrücklich erlaubter Quellenbereinigung. Abbruch und Neustart dürfen keine Daten verlieren.
- Einheitliche Bibliotheksansicht mit Storage-Filter, Symbolen für lokal/remote/offline/archiviert, Offline-Pin für Alben/Medien, LRU-/Budget-basiertes Caching, kontrollierte Vorschau-Auflösung. Schreib-/Importjobs dürfen Offline-Pins nicht als gewöhnliche Cache-Einträge löschen.
- Für S3: keine Vollbucket-Scans oder vollständigen Originaldownloads bei jedem Blättern; indexierte Katalogabfragen, Preview/Range Reads, begrenzte Parallelität und Anzeige gemessener Bytes/Requests; keine erfundenen Kosten. Benutzer definieren explizit, was in die Cloud kopiert werden darf.
- Replikation ist kein vollständiges Backup. Sichere Katalog, Metadaten und Originale mit nachvollziehbarem Restore und Schutz gegen versehentlich replizierte Löschung.

## 9. Import Engine und Integration

### IMP-01 Allgemeiner Import
- Einheitlicher Wizard: Quelle wählen, Referenz/Kopie, Zielbibliothek/-provider, Dry Run, Vorschau von Anzahl/Grösse/Dateitypen, Duplikaten, Metadaten, Konflikten und beabsichtigten Operationen. Kopieren statt Löschen als Default.
- Lokale Ordner, mountbare Kamera-/SD-Karten-/Smartphone-Volumes, Drag & Drop und Browser-Upload. MTP/PTP nur nach PoC und tatsächlicher OS-Unterstützung; biete ansonsten File-Export/Ordnerimport als ehrlichen Fallback.
- Große Importe streamen, Job in persistenten Etappen durchführen, Idempotenz, Fehlerbericht, Retry, Abbruch, Wiederaufnahme. Quellen nicht löschen und Originalqualität erhalten. Keine Duplikate derselben externen Medienidentität bei Wiederholung; Konflikte nicht verdecken.

### IMP-02 Apple Fotos / iCloud
- Auf macOS nativer Import via autorisiertem PhotoKit, mit schmalem Swift-/Objective-C-Adapter. Abgelehnte/eingeschränkte Berechtigung korrekt behandeln, Originalressourcen herunterladen soweit vom System erlaubt und verfügbar, Asset-Identifier/Provenienz speichern, Alben, Aufnahmedatum, verfügbare Titel/Beschreibungen/Metadaten sowie Live-Photo-Komponenten berücksichtigen. Niemals interne Apple-Library-DB als autoritativen und unangekündigten Zugriff missbrauchen.
- Plattformübergreifend Import exportierter Originale, Albumordner, XMP/IPTC-Sidecars und heruntergeladener iCloud-Fotos; optional bereits gerenderte Bearbeitung als eigene Variante erfassen. Apple-spezifische Bearbeitungsschritte und Albumbeziehungen nur übernehmen, soweit zugänglich und sinnvoll abbildbar.
- Keine inoffizielle Apple-ID-Anmeldung, keine Speicherung von Apple-Passwörtern, kein Scraping von iCloud und keine Zusage eines transparenten vollständigen Cloud-Mirroring über nicht vorhandene APIs.

### IMP-03 Google Fotos
- Google Takeout-Archive (auch mehrere Teile) und entpackte Verzeichnisse nativ unterstützen. Zip-Slip/Path Traversal, Zip Bombs, Dateigrössen und Speicherbudget prüfen; streaming/staged Verarbeitung; kein ungeprüftes Entpacken grosser Archive.
- JSON-Sidecars, Mediennamen, capture date, Zeitzone, Beschreibung, GPS und Albumzusammenhänge soweit tatsächlich im Export vorhanden, divergierende Formate/Timestamp-Regeln und Fehlzuordnungen behandeln. Matching nie ausschliesslich durch Dateinamen bei Kollision, ambiguities anzeigen. Google-Takeout-typische Wiederholungen von Medien in Albumordnern erkennen; logische Zuordnung erhalten.
- Autorisierter Import über offizielle Google Photos Picker API mit OAuth, benutzerinitiierter Auswahl und wiederkehrendem selektivem Import, sichere Token-Ablage, Disconnect/Revoke, Retry/Quota/Timeout. Keine alten entfernten Scopes verwenden.
- Seit den Änderungen der Google Photos APIs im März 2025 ist eine allgemeine Vollbibliotheksabfrage über die Library API nicht mehr das verlässliche Modell. Verwende Google Takeout für vollständige Migration, Picker für Auswahl. Prüfe zum Implementierungszeitpunkt offizielle aktuelle Endpoints, Scope-Regeln, Nutzungsbedingungen, Verifizierungs- und OAuth-Anforderungen. Kein Scrap­ing und keine unzulässige Hintergrundsynchronisation versprechen.
- Integration ausschließlich nach aktueller Provider-Policy. Externe API-Änderungen über Adapter und Contract-Tests isolieren.

### IMP-04 Weitere Migrationen
- Import eigener Export-Manifeste nach ABI-/Schema-Version; optional Picasa-/andere XMP-/Ordnerexporte mit dokumentierten Grenzen.
- Immich-Connector als nachgelagerte Option: offizieller REST-API-Zugriff, read-only Import/Auswahl/Download mit Provenienz und Metadaten/Albumbezug soweit API erlaubt. Authentifizierung und API-Kompatibilität prüfen. Keine direkten DB-Writes, kein Fork und kein Kopieren von AGPL-Implementierungen ohne Lizenzentscheidung. Bestehende Immich-Installationen unangetastet lassen. Beta darf diese optionale Integration ausweisen, aber nicht als fertige Funktion vortäuschen.

Offizielle Referenzen für erneute Prüfung:
- https://developers.google.com/photos/support/updates
- https://developers.google.com/photos/picker/
- https://developer.apple.com/documentation/photokit
- https://support.apple.com/guide/photos/export-photos-videos-and-slideshows-pht6e157c5f/mac
- https://docs.aws.amazon.com/AmazonS3/latest/userguide/Welcome.html
- https://docs.immich.app/ (für optionale Kompatibilität; nicht als Design- oder Codevorlage).

## 10. Familienmediathek, Identität, Sicherheit

### IAM-01 Bibliotheken und Rollen
- Lokaler Einzelplatz ohne Benutzerkonto; OS-Benutzer kontrolliert den lokalen Zugriff.
- Server mit eindeutigen Konten und authentisierten, revokablen Sessions. Initialer Admin-Onboarding-Flow sicher und einmalig, keine Standardpasswörter.
- Rollen pro Bibliothek: Administrator, Bearbeiter, Betrachter; explizite Rechte zum Import, Download, Erstellen, Ändern, Freigeben und Löschen. Nur Admin endgültige physische Löschung bzw. Konfiguration von Speicherorten; Bibliotheks- und Mandantengrenzen auf API-, Katalog- und Storage-Ebene erzwingen.
- Private und gemeinsame Bibliotheken; persönliche Favoriten/Bewertungen, gemeinsam freigegebene Alben, optional eingeschränkte Share-Links mit Ablauf, Widerruf und granularen Rechten. Kein öffentliches Teilen ohne Willensentscheidung. Keine Leaks über Thumbnails, EXIF, Suche, URLs, Downloads, API-Metadaten, Jobfortschritt oder Caches.
- Authentisierung über etablierte sichere Libraries mit modernem Passwort-Hashing, Session-Rotation, Cookie-/CSRF-Schutz, Rate Limits, optionale externe OAuth/OIDC-Integration. Keine selbst entworfene Krypto oder Klartextpasswörter.
- Cloud-Profil strikt tenant-scoped; serverseitige Autorisierung bei jeder Ressource, auch bei presigned URLs. Pro-Mandant Jobs/Storage/Quoten, keine mandantenübergreifende Deduplikation als ungewollter Existenzkanal. Tests für IDOR/BOLA, Cross-Tenant und Share-Widerruf.

### SEC-01 Desktop und Netzwerk
- Lokaler IPC-/HTTP-Server bindet nur Loopback bzw. OS-privates IPC; zufälliger Port oder kontrollierte dynamische Bindung, sichere kurzlebige Bootstrap-Sessions, serverseitig authentisierte Calls, CSRF-/Origin-/Host-Validation gegen DNS-Rebinding. Keine beliebigen lokalen Dateipfade per Browser-URL. Remote Mode nur bewusst mit Auth und TLS, CORS deny-by-default. Keine unauthentisierte LAN-Freigabe.
- Tauri least privilege, restriktive CSP, keine Ausführung externer Webseiten als privilegierte WebView, keine unbeschränkte Shell-/Filesystem-Capability. Native Systemdialoge statt unsicherer Custom-Pfade.
- Medien und Metadaten sind potentiell nicht vertrauenswürdig. Begrenze Bilddimensionen, Byte-Grösse, Parse-/Decode-Zeit und Speicher, Handle korrupte Dateien, SVG/HTML nicht als aktiven Code rendern, Thumbnail-/Video-Worker möglichst isolieren; schütze FFI und subprocess-Aufrufe. Keine Remote-URL-Importe ins interne Netzwerk ohne geeignete Sicherheitskontrollen.
- Logs redigieren; keine Foto-Metadaten mit GPS, Pfade, Tokens oder Credentials in Telemetrie/Fehleruploads ohne Wissen des Users. Lokal Default-offline, dokumentierte erlaubte ausgehende Verbindungen (z. B. bewusst Google Picker, S3, Updates, Karten).
- Security- und Privacy-Dokumentation, Threat Model, Dependency Audits, SBOM, Lizenzhinweise, bekannte Restrisiken. Hochkritische bekannte Schwachstellen blockieren Release.

### OPS-01 Backup / Restore
- Geführte Sicherung des Katalogs (konsistenter DB-Snapshot), EditRecipes, Alben/Tags/Ratings, XMP/Manifest, Benutzerkonfiguration soweit sinnvoll; Originale optional per kontrolliertem Backup in anderen Speicher. Wiederherstellung offline und auf anderem PC/Server möglich, Credentials separat und sicher behandeln.
- Verifizierbare Restore-Tests mit neuen Installationen und vergleichbaren Counts/Hashes, migrations und Stichproben. Dokumentiere getrennte Backup-Verantwortlichkeiten, 3-2-1-Empfehlung, verschlüsselte Sicherung soweit implementiert und Recovery-Key-Handhabung.
- Katalog-/Provider-Reconciliation, Integritätsreport (fehlende, beschädigte, nicht verzeichnete Assets und Kopien), sichere Reparaturvorschläge. Thumbnails/Previews regenerierbar. Niemals automatisch unbekannte Dateien löschen.

## 11. UX- und Designkonzept

Erstelle ein eigenes, modernes Designsystem, nicht die visuell identische Kopie von Immich, Apple Fotos, Picasa, Lightroom oder anderen Anwendungen. Im Bootstrap-Programm zuerst eigene klickbare Wireframes/Screens als Design-Artefakte in docs/design ablegen, danach denselben tatsächlichen UI-Code iterativ entwickeln. Keine generischen Marketingtexte in der Anwendung. Bilder in Demo/Tests nur mit eigenen, generierten oder eindeutig lizenzierten Assets.

Marke: Kleinbuchstaben imgstow, schlichte Typografie, ruhige neutrale Oberflächen (dunkles Anthrazit/Navy im Dark Mode, neutrales Warmweiss im Light Mode), eine dezente Blau-/Petrol-Akzentfarbe, konsistente Abstände und Icons. Fotos stehen im Mittelpunkt, keine dekorativen Badges, keine lauten Farbflächen. Gestalte ein eigenständiges Icon (z. B. abstrahierte Bildkarte und Speicherform), keine Übernahme bestehender Markenassets.

Desktop-Zielaufbau (konzeptioneller Wireframe):

```text
┌─────────────────────────────────────────────────────────────────────┐
│ imgstow  [Mediathek wechseln]      [Suchen und filtern]    [Import+] │
│          Mediathek | Betrachter | Bearbeiten | Organisation        │
├─────────────────┬───────────────────────────────────┬──────────────┤
│ MEDIATHEK       │ Aufnahmezeit / Titel / Filter      │ DETAILS      │
│ Alle Medien     │ [Raster][Liste][Zeit][Karte]       │ Dateiname    │
│ Favoriten       │ ┌────┐ ┌────┐ ┌────┐ ┌────┐        │ EXIF         │
│ Zu bewerten     │ │    │ │    │ │    │ │    │        │ Sterne/Tags  │
│ ALBEN           │ └────┘ └────┘ └────┘ └────┘        │ Speicherort  │
│ ▸ Familie       │ ┌────┐ ┌────┐ ┌────┐ ┌────┐        │ Verfügbarkeit│
│ ▸ Ferien        │ │    │ │    │ │    │ │    │        │              │
│ SMART ALBEN     │ └────┘ └────┘ └────┘ └────┘        │              │
│ ORDNER/SPEICHER │                                   │              │
├─────────────────┴───────────────────────────────────┴──────────────┤
│ 12'450 Medien · 3 ausgewählt         Hintergrundjobs · Zoom        │
└─────────────────────────────────────────────────────────────────────┘
```

Arbeitsbereiche:
1. **Mediathek**: Navigation, echte/virtuelle Ordner, Filter, Raster, metadatenbezogene rechte Leiste.
2. **Betrachter**: grosse Vorschau, Filmstrip, Zoom, Vollbild, Vergleich, Metadaten und schnelle Bewertung.
3. **Bearbeiten**: zentrale Foto-/Videovorschau, gruppierte einfache Controls rechts, Histogramm, Preset-Auswahl, Undo/Redo, Before-After, Reset, Export. Kein technischer Jargon bei Grundfunktionen.
4. **Organisation**: Importmanager, Duplikate, Batch-Operationen, Regeln, Papierkorb; Speicheransicht mit Verfügbarkeit und Integritäts-/Replikationsstatus.
5. **Administration**: Nutzer/Library-Rollen, Storage-Verbindungen, Caching, Backup/Restore, Jobs, Einstellungen und Diagnose. Nicht im normalen Foto-Workflow aufdringlich.

Konfigurierbarkeit: Panels ein-/ausblenden/verschieben wo sinnvoll, variable Thumbnail-Grösse, Dark/Light/System, Tastaturkürzel, persönliche Sortierung, UI-Skalierung, Mehrmonitor-/Vollbild-Unterstützung, Deutsch/Englisch mit i18n ab Tag eins. Anpassung muss rücksetzbar sein; sicherer Fallback bei ungültigem gespeichertem Layout.

Erststart: wähle lokal/Server verbinden, lokal direkt einen Ordner wählen oder Bibliothek erstellen, Indexierung starten, erste Bilder bereits während des Scans sehen, Onboarding überspringbar. Kein Internet-/Marketing-/Login-Zwang im Einzelplatzbetrieb.

Accessibility: Tastaturnavigation, sichtbarer Fokus, semantische ARIA wo erforderlich, Screenreader-Labels, Kontrast, sinnvolle Tab-Reihenfolge, keine reine Farbcodierung kritischer Zustände, zugängliche Dialoge. Responsive Browser-Ansicht, mobile Bedienung zunächst Kernabläufe (Betrachten/Hochladen/Organisieren) unterstützen soweit im Web-Beta-Profil möglich; ausgefeilte mobile PWA/Offline-Foto-Uploads und native App später.

Interaktionsregeln: verständliche Empty States, Fortschritt und Cancel für lange Jobs, Retry/Fehler pro Item, keine falschen Erfolgsmeldungen. Kritische Operationen mit Ziel, Umfang und Folgen anzeigen. Speichere Einstellungen pro Nutzer/Bibliothek. Kein Destructive Default.

## 12. Performance, Ressourcen und Teststrategie

Qualitätsziele, auf dokumentierter Referenzhardware und reproduzierbaren Testdaten zu messen:
- 100'000 Medien als reguläre Katalog-Testgrösse. Skalierungstest mit 1'000'000 synthetischen **Katalogdatensätzen**, ohne 1 Mio. reale Fotos als notwendige CI-Voraussetzung. Separat realistische Medien-Fixtures für Decode/Thumbnails und reale Importlast mit dokumentiertem Umfang.
- Warmstart-Zielzeit < 2 Sekunden bis nutzbarer Mediathek im lokalen Modus (Hardware, warm/kalt, Größe und Messpunkt dokumentieren).
- Warm indexierte Standardsuche p95 < 200 ms auf 100'000 Datensätzen; Query- und Rendering-Zeit getrennt messen. Komplexe Filter separat messen, Remote-Latenzen separat ausweisen.
- 60-FPS-Ziel bei Scrollen mit gecachten Thumbnails auf 60-Hz-Referenzgerät; Frame-Time-Verteilung bzw. dropped frames messen. Keine Vollauflösungs-Originale in Grid-Ansicht, DOM-Virtualisierung.
- Editor-Preview bei repräsentativen hochauflösenden Bildern mit messbarer, flüssiger Reglerreaktion; definierter Zielwert nach Foundation-Benchmark. Keine UI-Blockierung durch Decoding, Export oder Scan.
- Konfigurierbare Cache-Grösse und Worker-Limits; CPU/RAM/I/O begrenzen, Cancellation, Backpressure, Prioritäten für sichtbare Medien und interaktive Aktionen. Metriken für Cache Hit Ratio, Median-/p95-Verarbeitungszeit, DB-Queries und Memory Peaks.
- Keine versehentliche Originaländerung: Byte-Hash vor/nach Bearbeitung und Export. Kein Datenverlust bei Prozessabbruch während Import, Move, Replikation, EditRecipe-Commit oder Sidecar-Write.
- Lokal ohne Netz erreichbar; nach Netzwerkausfall bleiben verfügbare Medien benutzbar, nicht verfügbare werden ehrlich gekennzeichnet.
- File-/Object-Storage-Contract-Tests (unreachable, read-only, disk full, quota, concurrent writes, checksum mismatch, missing/changed object, multipart retry, auth denied).
- Strukturierte Fehlertests, Backoff/Retry Caps, keine Endlosschleifen oder unbounded fanout. Golden Images für Crop/Rotate/Colour mit Toleranzen, RAW/Testmatrix, Video-Export-Probe, XMP/Takeout-Roundtrip, Failover/Crash-Injection, SQLite/Postgres-Parität.
- Web- und Desktop-E2E-Tests mit reproduzierbaren Testmedien, mindestens: Erststart, externer Ordner, Import, Suche, Album, Rating, non-destructive edit, Export, Papierkorb/Restore, Rechte, Offline-Provider, S3-Provider, Migration.
- Native Smoke Tests pro Windows/macOS/Linux, Tests auf mindestens einer Arch-Linux-Umgebung oder dokumentierte auf echte Arch-Installation zu übertragende Testanleitung und klarer Status. Teste ARM64/x86_64 soweit Build-Artefakte dafür angeboten werden.
- CI: rustfmt, Clippy, cargo test, Frontend Typecheck/Lint/Tests, sichere Dependency-Prüfung, Build und Paketierung, API-Schema Drift, DB-Migrationen. Negative Security-Tests und Fuzzing besonders untrusted Parser/Path-Handling soweit sinnvoll.
- Setze keine willkürliche Testabdeckung als Ersatz für Risikoabdeckung. Messziele sind Zielwerte, nicht bereits erfüllte Zusicherungen. Veröffentliche tatsächlich gemessene Resultate, Fehlermeldungen und Abweichungen. Eine nicht getestete Plattform darf nicht als bestanden bezeichnet werden.

## 13. Verbindliches Entwicklungsprogramm

Lege zu Beginn docs/planning/development-program.md und eine kleine Status-/Akzeptanzmatrix an. Die folgende Reihenfolge ist verbindlich in dem Sinn, dass Qualitäts- und Datensicherheitsgrundlagen vor produktivem Medienbetrieb vorhanden sein müssen. Vertikale Spikes für spätere Risiken frühzeitig sind erwünscht.

| Phase | Ziel und Lieferumfang | Gate (Definition of Done) |
| --- | --- | --- |
| M0 — Foundation | Workspace, Build, Design/Wireframes, ADRs, Threat Model, PoC native Bibliotheken/RAW/Video, gemeinsame SPA, lokale API und Server, CI, Mini-DB/Storage-Contract. | Hello-World-Media-Slice und reale Decode-/Preview-Demo auf den Zielplattformen soweit Runner verfügbar; Abweichungen dokumentiert, Lizenzinventar, PoC-Ergebnisse, Tracking. |
| M1 — Library | Datenmodell, SQLite, Import/Referenz, Scan/Jobs, Thumbnail-Cache, Raster/Timeline, Ordner, Alben, Bewertung/Tags, Suche/Filter, Katalog-Export und Papierkorb. | 100k Katalogtest, vorhandener Ordner ohne Originaländerung, idempotenter Wiederimport, offline Laufwerk sicher, Start/Search benchmark, E2E. |
| M2 — Photo | Viewer, Vergleich, Diashow, non-destructive editor, RAW, Hist/Kurven/Filter/Presets, XMP, Stapeloperationen und Export. | Original-Hash identisch, Undo/Redo, Recipe-Neustart, Preview/Render Golden Tests, Formatmatrix, reale Exportdatei. |
| M3 — Video | Videoindex/-player, Poster/kompatible Preview, Trim/Rotate/Convert, FFmpeg-Jobs und Ausgabefehler. | Original unverändert, Decode/Probe/Output validiert, Abbruch/Retry/Resource Tests. |
| M4 — Storage & Import | NAS, native S3 und kompatible Anbieter, vier Speichermodi, lokale Caches/Offline, Replikation/Migration, Takeout/Picker/Apple-Adapter. | End-to-End S3 Contract + optional echter autorisierter Bucket; Retry/Crash/SHA/Migration, Takeout-Fixtures, Apple Export-Fixtures und macOS-PhotoKit-Test; reale OAuth-Integration soweit autorisiert, sonst Einschränkung klar. |
| M5 — Family & Server | Mehrbenutzer und pro-Library-RBAC, private/gemeinsame Libraries, Auth/Sharing, Headless Server, Compose x86/ARM, Backup/Restore, mehrere Desktop-Clients. | Zwei oder mehr Nutzer gleichzeitig, negative Zugriffstests, Konflikte, konsistenter Restore, Docker-Smoke und Versionskompatibilität. |
| M6 — Web & Cloud-ready | Vollwertige Web-UI, remote Desktop, responsive Viewer/Upload, PostgreSQL-Parität, isolierte Tenants, BYOS-Konfig, Cloud-Deployment-Vorlage und Betriebshandbuch. | Cloud-Profil mit Testmandanten lokal/Testumgebung, Cross-Tenant-Tests, Auth/TLS-Konfiguration, keine realen Gebühren/Deployment ohne Zustimmung. |
| M7 — Beta | Cross-Platform Packaging, Release Notes, Benchmark-/Security-Audit, End-to-End/Recovery, Bugfixes, Installations-/Benutzerhandbuch, dokumentierte Grenzen. | Release-Checklist abgeschlossen, testbare Artefakte (oder explizit blockierte Artefakte), keine kritischen Sicherheits-/Datenverlustfehler, offene Risiken transparent, Beta-Version eindeutig ausgezeichnet. |

### Prioritäten und Umgang mit Blockern

Desktop, sicherer lokaler Katalog, nichtdestruktive Bearbeitung, Storage-Abstraktion und echte S3-Funktionalität haben Priorität gegenüber einem verfrühten öffentlichen Cloud-Produkt. Plane die Cloud-Isolation dennoch von Anfang an, damit die Architektur nicht aufgegeben werden muss. Mobile PWA-Vertiefung, Immich-Connector, Cloud-Billing und produktiver SaaS-Betrieb sind nach der Beta mögliche Folgeprogramme, keine Voraussetzung für eine lokale Beta.

Markiere Features als Planned / In Progress / Implemented / Verified / Blocked. Implemented bedeutet tatsächlich ausführbarer Code, Verified bedeutet konkrete Testevidenz. Abweichungen von einer bestätigten Muss-Anforderung nur nach Freigabe; externe Freigabe- oder Plattformblocker offen als Einschränkung melden. Keine stillschweigenden Scope-Reduktionen.

## 14. Beta-Definition und Liefergegenstände

Vor Freigabe der Beta muss Folgendes im Repository vorhanden und nachvollziehbar sein:

- Vollständiger Quellcode im Rust/Cargo-Workspace und Svelte-Frontend; Build mit dokumentierten Kommandos aus sauberem Checkout.
- Windows-Installer (.msi/.exe), macOS-App/DMG (Intel/Apple Silicon gemäss geprüfter Plattformmatrix), Linux AppImage bzw. geeignete Paketartefakte (insb. Arch Linux; Paket-/Abhängigkeitsanleitung für frühe Beta). Signierung und Notarisierung dort, wo autorisierte Zertifikate vorhanden sind; nicht vorhandene Zertifikate oder Tests nicht vortäuschen. Signierungsfreigabe separat einholen.
- Headless Server Binary und reproduzierbares Docker-/OCI-Image/Compose. Konfigurationsbeispiele ohne echte Passwörter, Buckets, Schlüssel oder private Adressen; persistente Volumes, Migrations- und Update-Anleitung, Backup/Restore.
- API-Definition, dokumentiertes Versionsmodell, Designsystem/Wireframes, Architecture Overview mit Diagrammen, Datenmodell, wichtige ADRs, vollständige Capability-Matrix je Plattform/Betriebsmodell (nicht alle Browser-Codecs und nativen Funktionen gleich).
- Benutzerhandbuch in DE/EN mit Erstinstallation, Ordner-/NAS-/S3-Einrichtung, Apple-/Google-Import, Berechtigungsmodell, Bildbearbeitung, Export, Backup, Wiederherstellung, Datenportabilität, Troubleshooting und dokumentierten Grenzen.
- Benutzerfreundliche Fehlermeldungen, keine toten Controls, keine Demo-Features, die wie funktionsfähige Funktionen aussehen; nicht angebotene Features klar ausgeblendet oder explizit als nicht verfügbar ausgewiesen.
- Testbericht mit Plattformmatrix, Ergebnissen, Benchmarks, Datenintegrität und Crash-Recovery, Storage-/Import-Contract-Evidenz, Security-/Lizenzinventar, verbleibenden Blockern, Release Notes und bekannter Restarbeit.
- Ein sauberes Exit-Szenario: Export einer gesamten Testbibliothek samt verifizierten Originaldateien und Metadaten; Export in neu aufgebauter Mediathek wieder lesbar. Keine Abhängigkeit von einem alten Katalog, Cloud-Konto oder proprietären geschlossenen Format für den Zugriff auf Originale.

**Definition eines korrekten Endergebnisses:** Ein Benutzer installiert imgstow auf einem unterstützten PC, bindet seine vorhandenen Fotos ein, verwaltet sie in einer schnellen, verständlichen Mediathek, bearbeitet Bilder und Videos ohne Verlust der Originale, kann seine Originale sicher zwischen lokalen und S3-kompatiblen Speicherorten verwalten, nutzt bei Bedarf mit anderen Familienmitgliedern einen Server und greift per Browser auf dieselben erlaubten Inhalte zu. Die Anwendung ist nach einem Absturz wiederherstellbar und die tatsächliche Unterstützung ist prüfbar dokumentiert.

## 15. Unmittelbarer nächster Arbeitsauftrag

1. Prüfe den Repository-Ist-Zustand und alle anwendbaren Anweisungen.
2. Erzeuge README, Entwicklungsprogramm, initiale Architekturdiagramme, ADRs, Threat Model, Designkonzept und eine Traceability-Matrix mit diesem Prompt als Quelle.
3. Führe M0 durch: implementiere einen kleinen echten vertikalen Media-Slice (Ordner auswählen, Metadaten und ein reales Thumbnail erzeugen, katalogisieren, im gemeinsamen Frontend anzeigen, per Desktop und Headless Server verifizieren). Entscheide das konkrete Native-Build-/Deployment-Setup erst nach den PoC-Ergebnissen.
4. Dokumentiere die Resultate und arbeite anschliessend Schritt für Schritt entlang M1–M7 weiter.
5. Berichte nach jedem Meilenstein knapp über gelieferte Funktionen, Tests, tatsächliche Messergebnisse, verbleibende Risiken und nächste Schritte. Halte die Anwendung jederzeit startbar. Arbeite bis zu einer ehrlichen Beta, nicht bis zu einem scheinbar vollständigen Mockup.

**Beginne jetzt mit der Umsetzung.**
