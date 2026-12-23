# Benutzerhandbuch imgstow (0.1.0-beta.4)

Dieses Handbuch richtet sich an alle, die imgstow nutzen: in der Desktop-App
oder im Browser, verbunden mit einem imgstow-Server. Es beschreibt, was die
Beta heute kann.

Ausführlichere Anleitungen für alle, die imgstow installieren und betreiben:
- [Die Desktop-App installieren](../operations/desktop.md) (englisch)
- [Den Server betreiben](../operations/server.md) (englisch)
- [Das Cloud-Profil betreiben](../operations/cloud.md) (englisch)
- [Sichern und wiederherstellen](../operations/backup.md) (englisch)
- [Was jede Plattform und jedes Betriebsmodell bietet](capabilities.md) (englisch)

## Inhalt

1. [Über diese Beta](#über-diese-beta)
2. [Erste Installation](#erste-installation)
3. [Sich zurechtfinden](#sich-zurechtfinden)
4. [Ordner](#ordner)
5. [Netzwerkfreigaben und NAS](#netzwerkfreigaben-und-nas)
6. [S3-Speicher](#s3-speicher)
7. [Importieren](#importieren)
8. [Apple Fotos und Google Fotos](#apple-fotos-und-google-fotos)
9. [Ordnen](#ordnen)
10. [Ansehen, suchen und die Karte](#ansehen-suchen-und-die-karte)
11. [Duplikate und ähnliche Fotos](#duplikate-und-ähnliche-fotos)
12. [Fotos und Videos bearbeiten](#fotos-und-videos-bearbeiten)
13. [Exportieren](#exportieren)
14. [Konten, Rollen und Teilen](#konten-rollen-und-teilen)
15. [Zwischen Speichern verschieben und kopieren](#zwischen-speichern-verschieben-und-kopieren)
16. [Sicherung](#sicherung)
17. [Wiederherstellung](#wiederherstellung)
18. [Portabilität: imgstow verlassen oder die Installation umziehen](#portabilität-imgstow-verlassen-oder-die-installation-umziehen)
19. [Einstellungen](#einstellungen)
20. [Tastenkürzel](#tastenkürzel)
21. [Fehlerbehebung](#fehlerbehebung)
22. [Grenzen dieser Beta](#grenzen-dieser-beta)

## Über diese Beta

imgstow ist eine Mediathek für deine Fotos und Videos. Es katalogisiert sie
dort, wo sie liegen: in Ordnern auf deinem Computer, auf einem NAS oder in
einem S3-Speicher. Du kannst sie bewerten, verschlagworten, in Alben ordnen,
suchen, bearbeiten und exportieren.

imgstow gibt es in drei Formen mit derselben Oberfläche:
- **Die Desktop-App** für Linux, Windows und macOS. Sie führt ihren Katalog auf deinem Computer und braucht kein Konto.
- **Ein eigener Server** für einen Haushalt, genutzt im Browser oder aus der Desktop-App. Alle erhalten ein Konto.
- **Das Cloud-Profil**, ein Server für viele Haushalte. In dieser Beta läuft es nur als lokale Testumgebung.

Was du vor dem Start wissen solltest:
- **Das ist eine Beta.** Version 0.1.0-beta.4 ist eine öffentliche Testversion. Unter Windows und macOS ist sie eine frühe Beta: Die Installationsprogramme sind nicht signiert.
- **Deine Originale werden nie verändert.** imgstow liest die Dateien in hinzugefügten Ordnern nur. Bewertungen, Schlagwörter, Alben und Bearbeitungen liegen im Katalog von imgstow. imgstow schreibt nur diese Dateien: die Kopien in Ordner, die es für dich verwaltet, die XMP-Sidecars neben diesen Kopien sowie die Exporte und Sicherungen, die du anforderst.
- **Mach Sicherungen.** Sichere deine Originale und den Katalog, siehe [Sicherung](#sicherung).

**Probleme melden.** Eröffne ein Issue im GitHub-Repository des Projekts,
<https://github.com/pblumer/imgstow>. Nenne deine Version, dein System und die
Schritte, die zum Problem führen. Sicherheitsprobleme meldest du vertraulich
dem Repository-Inhaber auf GitHub, nicht in einem öffentlichen Issue (siehe
`SECURITY.md`).

## Erste Installation

### Die Desktop-App installieren

Die Downloads findest du auf der Releases-Seite des Projekts auf GitHub. Jedes
System hat eigene Schritte; [desktop.md](../operations/desktop.md) beschreibt
sie im Detail.

- **Linux:** Das Arch-Paket und das .deb-Paket (Debian 13, Ubuntu 24.04 oder neuer) bringen die Medienwerkzeuge libvips und FFmpeg mit.
- **Windows (frühe Beta):** Installiere das MSI. Ab 0.1.0-beta.3 bringt es libvips und FFmpeg mit; für ältere Versionen siehe [desktop.md](../operations/desktop.md). Windows warnt, weil das Installationsprogramm nicht signiert ist: Wähle **Weitere Informationen → Trotzdem ausführen**.
- **macOS (frühe Beta, macOS 12 oder neuer):** Öffne das DMG und zieh imgstow in «Programme». Ab 0.1.0-beta.4 bringt die App libvips und FFmpeg mit; für ältere Versionen siehe [desktop.md](../operations/desktop.md). Die App ist nicht notarisiert, darum verweigert macOS den ersten Start: Wähle danach **Dennoch öffnen** unter **Systemeinstellungen → Datenschutz & Sicherheit**.

Vergleiche jeden Download mit `SHA256SUMS`, bevor du ihn installierst.

### Die erste Mediathek einrichten

Startet imgstow ohne Mediathek, zeigt es **Mediathek einrichten**.

1. Gib einen **Name der Mediathek** ein oder behalte **Meine Fotos**.
2. Gib den **Ordner mit Fotos und Videos** ein. In der Desktop-App öffnet **Ordner wählen…** den Ordnerdialog deines Systems.
3. Wähle **Ordner hinzufügen und Scan starten**.

Die ersten Fotos erscheinen schon während des Scans. Du kannst auch **Später**
wählen und Ordner später hinzufügen.

### Einen Server zum ersten Mal einrichten

Wer den Server betreibt (siehe [server.md](../operations/server.md)), startet
ihn einmal. Beim ersten Start gibt der Server einen Einrichtungslink mit einem
einmaligen Code aus.

1. Öffne den Einrichtungslink im Browser. imgstow zeigt **imgstow einrichten**.
2. Ist das Feld **Einrichtungscode** leer, füge den Code aus dem Link ein (den Teil nach `#setup=`).
3. Gib **Dein Name**, einen **Benutzername** und ein **Passwort** (mindestens 10 Zeichen) ein, und **Passwort wiederholen**.
4. Wähle **Administrator anlegen**.
5. Du bist angemeldet. Richte deine erste Mediathek wie oben beschrieben ein.

Auf einem Server muss ein Ordner in einem der Medienordner liegen, mit denen
der Server gestartet wurde (`--media-root`). Das Ordnerfeld nennt sie.

### Bei einem Server anmelden

Öffne die Adresse des Servers im Browser und gib deinen **Benutzername** und
dein **Passwort** ein. Nach zu vielen falschen Passwörtern lässt dich imgstow
ein paar Minuten warten.

### Einen Server aus der Desktop-App öffnen

1. Öffne **Einstellungen** und geh zu **Server**.
2. Gib einen **Name** und die **Adresse (https://…)** ein und wähle **Server hinzufügen**.
3. Wähle **Öffnen**. Der Server öffnet sich in einem eigenen Fenster, mit Name und Adresse im Titel. Melde dich dort an.

Die Desktop-App prüft, ob die Adresse antwortet, ob dort imgstow läuft, ob es
zu dieser Version passt und ob das Zertifikat deinem Computer vertrauenswürdig
ist. Selbstsignierte Zertifikate werden abgelehnt. Zwischen einem
Serverfenster und den Mediatheken auf deinem Computer wird nichts übertragen,
ausser du exportierst oder importierst es selbst.

## Sich zurechtfinden

Das Fenster hat vier Teile:
- **Die Seitenleiste** links: **Alle Medien**, **Favoriten**, **Karte**, **Duplikate**, **Ähnliche Fotos**, **Papierkorb**, die **Ordner** der Mediathek, **Alben**, **Smart-Alben** und **Schlagwörter**. Unter den Ordnern stehen **Ordner hinzufügen**, **S3-Speicher hinzufügen**, **Importieren…** und **Exportieren…**.
- **Die obere Leiste:** die Mediathek (eine Liste, wenn du zu mehreren gehörst), **Einstellungen**, die Schaltfläche **Detailspalte** und auf einem Server **Abmelden**.
- **Das Raster** in der Mitte, darüber die Ansichtseinstellungen.
- **Die Statusleiste** unten: laufende Jobs mit ihrem Fortschritt, **Probleme anzeigen** und der **Job-Verlauf**.

Auf dem Handy liegt die Seitenleiste hinter der Schaltfläche **Menü**. Ein
Tippen öffnet ein Foto; langes Drücken startet die Auswahl, und die Leiste
unten bietet **Ordnen** und **Fertig**.

### Medien auswählen

- Klicke ein Medium an, um es auszuwählen. Shift-Klick wählt einen Bereich; Ctrl-Klick (Cmd-Klick auf dem Mac) fügt eines hinzu oder entfernt es.
- Ctrl+A (Cmd+A) wählt alles in der Ansicht.
- Doppelklick oder Enter öffnet den Betrachter.
- Die Detailspalte zeigt das ausgewählte Medium oder das, was du für die ganze Auswahl ändern kannst.

## Ordner

imgstow kennt zwei Arten von Ordnern:
- **Referenzierte Ordner** (markiert mit **nur lesen**): imgstow katalogisiert die Dateien dort, wo sie liegen. Es schreibt, verschiebt und löscht darin nie etwas.
- **Verwaltete Ordner** (markiert mit **verwaltet**): imgstow kopiert Importe hinein und darf dort XMP-Sidecars schreiben und Dateien löschen, wenn du es verlangst. Siehe [Importieren](#importieren).

### Einen Ordner hinzufügen

1. Wähle in der Seitenleiste **Ordner hinzufügen**.
2. Gib den Ordner ein oder wähle in der Desktop-App **Ordner wählen…**.
3. Wähle **Hinzufügen und scannen**.

Die Desktop-App kann jeden Ordner hinzufügen, den du lesen kannst. Ein Server
akzeptiert nur Ordner in seinen Medienordnern.

### Einen Ordner erneut scannen

Fahre in der Seitenleiste mit der Maus über den Ordner und wähle **{folder}
erneut scannen**. Scans sind inkrementell: Nur neue und geänderte Dateien
werden gelesen. Während ein Scan läuft, bietet die Statusleiste **Scan
pausieren**, **Scan fortsetzen** und **Scan abbrechen**. Ein unterbrochener
Scan lässt sich fortsetzen.

### Festlegen, welche Dateien katalogisiert werden

1. Fahre in der Seitenleiste mit der Maus über den Ordner und wähle **Scan-Regeln von {folder}**.
2. Gib unter **Nur einbeziehen** Muster wie `*.jpg` ein. Lass das Feld leer für alle Fotos und Videos.
3. Gib unter **Auslassen** Dateien oder Ordner ein, etwa `Private` oder `**/Exports/**`.
4. Wähle **Speichern** oder **Speichern und scannen**.

Ein Muster pro Zeile. `*` passt innerhalb eines Namens, `**` über Ordner
hinweg, `?` auf ein Zeichen. Gross- und Kleinschreibung spielt keine Rolle.
Medien, die schon im Katalog sind und die eine Regel auslässt, bleiben, wie
sie sind.

### Automatisch erneut scannen

Wähle im selben Dialog unter **Automatisch erneut scannen**: **Nein, nur auf
Wunsch**, **Alle 15 Minuten**, **Stündlich**, **Alle 6 Stunden** oder
**Einmal täglich**. Wo das Dateisystem Änderungen meldet, übernimmt imgstow
sie zusätzlich wenige Sekunden danach. Das Intervall deckt den Rest ab, etwa
Netzwerkfreigaben.

### Einen einzelnen Ordner ansehen

Wähle einen Ordner in der Seitenleiste, um seine Medien zu sehen. Der
Ordnerbaum zeigt die echten Unterordner. **Unterordner einbeziehen** nimmt die
Medien aller Unterordner in die Ansicht auf.

### Probleme beim Scannen

Eine Datei, die sich nicht lesen lässt, bleibt mit einem Platzhalter im
Katalog. Nach dem Scan listet **Probleme anzeigen ({count})** in der
Statusleiste jede Datei mit ihrem Grund auf. Der **Job-Verlauf** bewahrt die
letzten Scans, Importe und Exporte auf.

## Netzwerkfreigaben und NAS

imgstow liest ein NAS über den Ordner, den dein Betriebssystem einbindet:
- **Linux:** Binde die Freigabe ein, zum Beispiel unter `/mnt/nas`, und füge diesen Ordner hinzu.
- **Windows:** Verbinde die Freigabe mit einem Laufwerksbuchstaben und füge einen Ordner darauf hinzu.
- **macOS:** Verbinde dich im Finder mit dem Server und füge den Ordner unter `/Volumes` hinzu.
- **Server:** Binde die Freigabe auf dem Serverrechner in einem Medienordner (`--media-root`) ein, oder binde sie in den Container ein.

Was passiert, wenn die Freigabe nicht erreichbar ist:
- Ihre Medien behalten Bewertungen, Schlagwörter und Alben. Sie erscheinen als **Nicht verfügbar**.
- Der Ordner wird als offline angezeigt. imgstow markiert die Dateien nicht als fehlend.
- Ist die Freigabe wieder da, scanne den Ordner erneut.

Empfehlungen:
- Stelle für Freigaben **Automatisch erneut scannen** ein. Netzwerkdateisysteme melden Änderungen oft nicht.
- Leg den Katalog selbst auf eine lokale Festplatte. Unter Linux lehnt imgstow einen Datenordner auf einer Netzwerkfreigabe ab. Unter Windows (verbundene Laufwerke) und macOS kann es das nicht erkennen, die Wahl liegt also bei dir.
- Um Medien anzusehen, während die Freigabe weg ist, halte sie offline verfügbar (siehe [Offline-Kopien](#medien-offline-verfügbar-halten)).

## S3-Speicher

imgstow kann Fotos und Videos in einem S3-Bucket katalogisieren (Amazon S3 oder
ein S3-kompatibler Dienst) oder Importe dort ablegen.

### Einen Bucket hinzufügen

1. Wähle in der Seitenleiste **S3-Speicher hinzufügen**.
2. Fülle aus:
   - **Endpunkt**: Leer lassen für Amazon S3. Für andere Dienste gibst du deren Adresse ein, zum Beispiel `https://s3.example.ch`.
   - **Bucket**, und wahlweise **Ordner im Bucket (optional)**, **Region (optional)** und **Name (optional)**.
   - **Zugriffsschlüssel-ID** und **Geheimer Zugriffsschlüssel**. Zum Katalogisieren genügt ein Schlüssel, der nur lesen darf.
   - **Pfad-Adressierung (die meisten S3-kompatiblen Dienste)**, wenn dein Dienst das braucht.
3. Entscheide über **In diesen Speicher importieren (verwaltet)**:
   - **Aus:** imgstow liest die Objekte nur und verändert sie nie.
   - **Ein:** imgstow kopiert Importe in den Bucket und darf löschen, was es dort geschrieben hat. Der Bucket oder Ordner muss leer sein, und der Schlüssel muss schreiben und löschen dürfen.
4. Wähle **Prüfen, hinzufügen und scannen**.

imgstow prüft den Schlüssel, indem es den Bucket auflistet, bevor es ihn
speichert. Das Geheimnis wird auf dem Rechner gespeichert, auf dem imgstow
läuft, nie im Katalog, und nie wieder angezeigt.

Regeln für Adressen:
- `https://` ist Pflicht, ausser für den Rechner, auf dem imgstow läuft.
- Ein NAS oder ein lokaler S3-Server in deinem Heimnetz ist standardmässig erlaubt.
- Ein Server lässt sich so starten, dass er private Adressen ablehnt (`--s3-public-endpoints-only`) oder einfaches HTTP im lokalen Netz erlaubt (`--s3-allow-http`).
- Im Cloud-Profil müssen eigene Buckets unter öffentlichen HTTPS-Adressen liegen.

### Zugangsdaten erneut eingeben

Nach einer Wiederherstellung oder wenn sich der Schlüssel geändert hat:
1. Öffne **Scan-Regeln von {folder}** für den Speicher.
2. Gib unter **Zugangsdaten** den Schlüssel ein.
3. Wähle **Zugangsdaten prüfen und speichern** und scanne den Speicher dann erneut.

### Den Speicher des Dienstes nutzen (Cloud-Profil)

Stellt der Betreiber einer Cloud-Installation Speicher bereit, zeigt der
S3-Dialog **Speicher dieses Dienstes verwenden**. Ein Klick richtet ihn als
verwalteten Speicher für die Mediathek ein. Seinen Schlüssel siehst du nie.
**Einstellungen → Speicher dieses Dienstes** zeigt, wie viel du belegst, und
die Grenzen. Ist eine Grenze erreicht, werden Uploads und Importe abgelehnt;
gelöscht wird nichts.

## Importieren

Ein Import kopiert Fotos und Videos in einen verwalteten Ordner oder einen
verwalteten Bucket. Die Quelle wird nur gelesen, nie verändert oder geleert.

### Einen Ordner für Importe einrichten

Wenn du zum ersten Mal **Importieren…** wählst, fragt imgstow nach einem
**Ordner für importierte Medien**: einem leeren Ordner oder einem neuen Ordner
in einem bestehenden. Wähle **Ordner einrichten**. Du kannst auch einen
verwalteten S3-Speicher als Ziel verwenden.

### Von einer Speicherkarte oder aus einem Ordner importieren

1. Steck die Karte ein oder schliesse das Laufwerk an.
2. Wähle in der Seitenleiste **Importieren…**.
3. Hast du mehrere verwaltete Ordner, wähle das Ziel unter **Kopieren nach**.
4. Wähle unter **Importieren aus** die Option **Einem Ordner (Speicherkarte, Laufwerk, Handy-Ordner)** und gib den Ordner ein oder wähle ihn.
5. Wähle unter **Kopien ordnen** **Nach Jahr und Monat**, **Nach Jahr, Monat und Tag**, **Nach Jahr** oder **Alle in einem Ordner**.
6. Wähle **Vorschau erstellen**. Noch wird nichts kopiert.
7. Prüfe die Vorschau: **Gefunden**, **Wird kopiert** und **Ausgelassen**. Mit **Anzeigen** listest du **Zu kopieren**, **Duplikate** oder **Probleme** auf.
8. Wähle **{count} Dateien importieren**.

Jede Datei wird kopiert, anhand ihrer SHA-256-Prüfsumme geprüft und erst dann
in der Mediathek gezeigt. Dateien, die schon in der Mediathek sind, werden
ausgelassen. Ist ein Name schon vergeben, erhält die Datei eine Nummer. Du
kannst den Dialog mit **Im Hintergrund fortsetzen** schliessen. Wird der
Import unterbrochen, öffne **Importieren…** erneut und wähle **Import
fortsetzen**; nichts wird doppelt kopiert. **Plan verwerfen** verwirft eine
Vorschau, die du nicht willst.

Auf einem Server muss auch der Quellordner in einem Medienordner des Servers
liegen. Um von deinem eigenen Computer zu importieren, lädst du die Dateien
stattdessen hoch.

### Dateien von deinem Computer oder Handy importieren

1. Wähle **Importieren…** und dann **Dateien von diesem Computer**.
2. Wähle **Dateien auswählen…** oder zieh Fotos und Videos auf die Fläche. Du kannst Dateien auch irgendwo auf dem Fenster ablegen.
3. Wähle **Hochladen und Vorschau erstellen**, prüfe die Vorschau und starte den Import.

Dateien, die keine Fotos oder Videos sind, werden mit einem Hinweis
ausgelassen.

### Handys und Kameras

imgstow hat keine direkte Geräteverbindung. Schliesse das Handy oder die
Kamera als Laufwerk oder mit **Dateiübertragung** an und importiere dann
deren DCIM-Ordner. Unter Linux bindet der Dateimanager Handys unter
`/run/user/…/gvfs` ein. Auf dem Mac importierst du von einem iPhone zuerst
mit «Digitale Bilder» oder «Fotos».

### Live Photos und Motion Photos

Ein Live Photo (ein Foto und ein kurzes Video mit demselben Namen) und ein
Motion Photo (ein JPEG mit eingebettetem Video) erscheinen als ein Medium,
markiert mit **Live**. Im Betrachter spielt **Bewegung abspielen** das Video
ab. Importe halten das Paar zusammen.

## Apple Fotos und Google Fotos

### Aus Apple Fotos importieren

imgstow importiert Ordner, die aus Apple Fotos exportiert wurden. Die
Fotos-Mediathek selbst liest es nicht direkt.

1. Wähle in «Fotos» auf deinem Mac die Fotos aus und wähle **Ablage → Exportieren → Unbearbeitetes Original exportieren**.
2. Schalte **IPTC als XMP exportieren** ein. Jedes Foto erhält dann ein XMP-Sidecar mit Zeit, Ort, Titel, Bildunterschrift und Stichwörtern, die du in «Fotos» gesetzt hast.
3. Exportiere in einen Ordner.
4. Wähle in imgstow **Importieren…**, wähle diesen Ordner und fahre fort wie bei jedem Ordner.

Die Vorschau zeigt, wie viele Dateien ein XMP-Sidecar mitbringen. Die Sidecars
werden neben die importierten Dateien kopiert. Live Photos bleiben gepaart.
Nicht importiert werden: `.AAE`-Bearbeitungsdateien, Alben und Bearbeitungen
aus «Fotos». Willst du Bearbeitungen aus «Fotos» behalten, exportiere auch die
bearbeiteten Versionen.

Dasselbe funktioniert mit Sidecars aus Lightroom, darktable oder digiKam.

Auf einem Server legst du den Exportordner in einen Medienordner des Servers
und importierst ihn als Ordner. **Dateien von diesem Computer** nimmt nur Fotos
und Videos an, die Sidecars blieben also zurück.

### Einen Google-Takeout-Export importieren

1. Exportiere bei Google Takeout Google Fotos. Du erhältst ein oder mehrere Archive (`takeout-….zip` oder `.tgz`).
2. Leg alle Teile in einen Ordner. Entpacke sie nicht; ein entpackter Export funktioniert aber auch.
3. Wähle in imgstow **Importieren…** und wähle diesen Ordner.
4. imgstow erkennt den **Google-Takeout-Export** und entpackt die Archive sicher. Die Vorschau zeigt, wie viele Medien JSON-Daten haben, wie viele Alben und Favoriten mitkommen und was im Papierkorb von Google Fotos lag (ausgelassen).
5. Starte den Import.

Aufnahmezeit, Ort und Beschreibung kommen nur dann aus den JSON-Daten, wenn die
Datei selbst keine hat. Alben und Favoriten werden nach dem Kopieren gesetzt,
und die entpackten Archive werden dann entfernt.

Auf einem Server müssen die Archive in einem Ordner innerhalb eines
Medienordners des Servers liegen. Mit **Dateien von diesem Computer** lassen
sie sich nicht hochladen.

## Ordnen

Alle Änderungen in diesem Kapitel landen im Katalog. Die Dateien in
referenzierten Ordnern werden nie verändert.

### Bewerten, markieren und verschlagworten

Wähle ein oder mehrere Medien aus und öffne die Detailspalte:
- **Bewertung**: 0 bis 5 Sterne oder **Keine Bewertung**.
- **Favorit**.
- **Auswahl oder Ablehnung**: **Auswahl**, **Abgelehnt** oder **Ohne**.
- **Schlagwörter**: Tippe ein Schlagwort ein und wähle **Schlagwort hinzufügen**. Mit `/` bildest du Ebenen, zum Beispiel `Travel/Italy`. **Aus Auswahl entfernen** entfernt ein Schlagwort von allen ausgewählten Medien.

Tasten: 0–5 für Sterne, F für Favorit, P für Auswahl, X für Ablehnung, U für
ohne Markierung.

Änderst du mehrere Medien, fragt imgstow zuerst **{count} Medien ändern?** und
bietet dann **Anwenden**. Hat jemand anderes eines davon in der Zwischenzeit
geändert, bietet **Anderswo geändert** die Wahl **Trotzdem anwenden** oder
**So belassen**.

Auf einem Server gehören deine Sterne und Favoriten dir. Andere sehen ihre
eigenen Markierungen oder, wo sie keine gesetzt haben, die gemeinsamen
Markierungen der Mediathek.

### Wo Markierungen gespeichert werden

Für Medien in verwalteten Ordnern schreibt imgstow Bewertung, Favorit,
Markierung und Schlagwörter zusätzlich in ein XMP-Sidecar neben der Datei. Es
führt sie mit dem zusammen, was andere Programme dort geschrieben haben. Die
Detailspalte zeigt für jede Datei, wo ihre Markierungen liegen. In
referenzierten Ordnern bleiben die Markierungen im Katalog.

Die Detailspalte zeigt auch, was in der Datei selbst steht: Titel,
Beschreibung, Stichwörter, Urheber, Copyright und die Bewertung in der Datei.
imgstow liest diese Angaben aus der Datei oder ihrem XMP-Sidecar und ändert
sie nicht.

### Alben

- **Neues Album** und **Neuer Ordner** (für Albenordner) stehen in der Seitenleiste unter **Alben**.
- Um Medien hinzuzufügen, wähle sie aus und wähle in der Detailspalte **Zu Album hinzufügen**.
- **Aus diesem Album entfernen** nimmt ein Medium nur aus dem Album heraus.
- Sortiere in einem Album nach **Albumreihenfolge** und zieh Medien an eine neue Stelle, oder nutze **An den Anfang** und **Ans Ende**.
- **Als Titelbild verwenden** wählt das Titelbild.
- Über die Schaltfläche **{name} bearbeiten** eines Albums kannst du es umbenennen, verschieben oder mit **Löschen** löschen. Die Medien bleiben in der Mediathek.

### Smart-Alben

Ein Smart-Album zeigt jedes Medium, das seine Kriterien erfüllt. Wähle **Neues
Smart-Album** und kombiniere beliebig: **Medienart**, **Dateiformate**,
**Aufnahmezeitraum**, **Kameras**, **Objektive**, **Aufnahmeort**, **Nur
Favoriten**, Auswahl oder Ablehnung, **Schlagwörter (alle davon)**,
**Verfügbarkeit**, **Bearbeitung**, **Speicherorte** und **Importquelle**. Der
Dialog zeigt, wie viele Medien gerade passen.

### Papierkorb

- **In den Papierkorb** (oder die Entf-Taste) blendet Medien überall aus. Sie behalten ihre Bewertungen, Schlagwörter und Alben.
- Im **Papierkorb** holt **Wiederherstellen** sie zurück.
- Medien bleiben standardmässig 30 Tage im Papierkorb. Ändere das mit **Aufbewahren** in der Papierkorbansicht.
- **Endgültig entfernen** und **Papierkorb leeren** entfernen Medien aus dem Katalog. Das lässt sich nicht rückgängig machen.

Die Dateien bleiben, wo sie sind. Nur für Medien in verwalteten Ordnern kannst
du **Auch ihre {count} Dateien in verwalteten Ordnern löschen ({size})**
ankreuzen. Dateien in referenzierten Ordnern werden nie gelöscht. Eine Datei,
die sich seit dem Katalogisieren geändert hat, bleibt liegen.

## Ansehen, suchen und die Karte

### Durchsehen

Über dem Raster wählst du:
- **Anzeigen**: **Alle Medien**, **Fotos** oder **Videos**.
- **Sortierung**: **Neueste zuerst**, **Älteste zuerst** oder in Alben **Albumreihenfolge**.
- **Ansicht**: **Raster** oder **Liste**.
- **Gruppierung**: Jahr, Monat, Tag oder keine Gruppen.
- Die Filter **Bewertung**, **Markierungen** und **Speicher**. Auf einem schmalen Bildschirm liegen sie hinter **Filter**.

**Einstellungen → Vorschaugrösse** ändert die Grösse der Kacheln.

### Der Betrachter

Doppelklicke ein Medium oder drücke Enter. Der Betrachter bietet
**Vergrössern**, **Verkleinern**, **Vollbild**, **Diashow starten**,
**Filmstreifen**, **Bearbeiten** und die Videowiedergabe. Wähle genau zwei
Medien aus und drücke Enter, um sie nebeneinander zu sehen (**Vergleich**).

Videos laufen direkt aus dem Original, wenn dein Browser oder die WebView sie
abspielen kann. Sonst wandelt imgstow sie zuerst in eine Vorschau um (**Das
Video wird umgewandelt, damit es hier abgespielt werden kann …**). Die Details
zeigen, wie ein Video abgespielt wird, und nennen Codecs, die dein FFmpeg nicht
dekodieren kann.

### Suchen

Tippe in **Suchen** und drücke Enter. imgstow durchsucht Datei- und
Ordnernamen, Schlagwörter, Alben, Kameras und Objektive, ohne auf Gross- und
Kleinschreibung oder Akzente zu achten. Jedes Wort muss vorkommen. Die Suche
lässt sich mit allen Filtern kombinieren. Esc leert die Suche.

### Die Karte

**Karte** zeigt die Medien mit GPS-Position. Standardmässig zeigt sie nur die
Umrisse der Welt, und nichts wird aus dem Internet geladen.

So nutzt du eine echte Karte:
1. Wähle in der Karte **Karte wählen…** oder öffne **Einstellungen → Karte**.
2. Wähle **OpenStreetMap (weltweit)**, **swisstopo (Schweiz)** oder **Anderer Anbieter** (eine Kachel-URL und ein Quellenvermerk).
3. Wähle **Diesen Anbieter verwenden** und lade die Seite neu.

Dein Browser lädt dann Kartenkacheln von diesem Anbieter, der ungefähr sehen
kann, welche Orte du anschaust. Die Positionen deiner Fotos werden nie
gesendet. Auf einem Server kann nur ein Server-Administrator den
Kartenanbieter ändern.

## Duplikate und ähnliche Fotos

### Identische Medien

**Duplikate** listet Medien mit genau gleichem Inhalt (gleiche Prüfsumme) auf.
1. Wähle für jede Gruppe, welches Medium du **Behalten** willst. imgstow schlägt eines vor.
2. Lass **Bewertung, Favorit, Schlagwörter und Alben der anderen übernehmen** eingeschaltet, damit die Ordnung erhalten bleibt.
3. Wähle **Behalten, {count} in den Papierkorb** oder **Auswahl für {count} Gruppen anwenden**.

Markiere eine Gruppe als **Beabsichtigt**, wenn du die Kopien willst. Die
anderen kommen in den Papierkorb, wo du sie wiederherstellen kannst. Dateien
werden nicht angetastet.

### Ähnliche Fotos

**Ähnliche Fotos** findet verkleinerte oder bearbeitete Kopien und Bilder einer
Serie. Wähle unter **Wie ähnlich** **Fast gleich** oder **Ähnlich**. Nichts
wird für dich gewählt: Kreuze an, was du nicht brauchst, und verschiebe es in
den Papierkorb, oder wähle **Geprüft, alle behalten**.

## Fotos und Videos bearbeiten

Bearbeiten verändert nie das Original. imgstow speichert ein Rezept deiner
Bearbeitung und berechnet das Ergebnis, wenn es gebraucht wird.

### Ein Foto bearbeiten

1. Öffne das Foto im Betrachter und wähle **Bearbeiten** (oder drücke E).
2. Nutze die **Einstellungen**:
   - **Geometrie**: **Nach links drehen**, **Nach rechts drehen**, **Horizontal spiegeln**, **Vertikal spiegeln**, **Zuschneiden** mit einem **Seitenverhältnis**, **Begradigen**.
   - **Licht**: **Auto-Tonwert**, **Belichtung**, **Kontrast**, **Lichter**, **Tiefen**, **Weiss**, **Schwarz**.
   - **Farbe**: **Schwarzweiss**, **Temperatur**, **Tönung**, **Sättigung**, **Dynamik**.
   - **Kurven**: pro Kanal; klicke, um einen Punkt hinzuzufügen, zieh ihn, um ihn zu verschieben, doppelklicke, um ihn zu entfernen.
   - **Details**: **Schärfen**, **Rauschreduktion**, **Vignette**.
3. Das **Histogramm** folgt deinen Änderungen. Halte **Vorher** oder die Taste `\` gedrückt, um das Original zu sehen.
4. Wähle **Editor schliessen**. Deine Bearbeitung wird laufend gespeichert.

**Rückgängig** und **Wiederherstellen** funktionieren auch über Neustarts
hinweg. **Alles zurücksetzen** kehrt zum Original zurück.

### Varianten

Ein Foto kann mehrere Bearbeitungen haben. Wähle **Neue Variante**, um eine
weitere zu beginnen, und wechsle unter **Variante** zwischen ihnen. **Variante
löschen** entfernt eine endgültig.

### Presets

Ein Preset bewahrt den Look: Licht, Farbe, Kurven und Details. Zuschnitt und
Drehung bleiben bei jedem Foto.
- Im Editor: **Als Preset sichern…**, eines unter **Presets** anwenden, oder eine Preset-Datei mit **Exportieren** und **Importieren…** weitergeben.
- Für viele Fotos: Wähle sie aus und wähle in der Detailspalte **Preset anwenden…**. Jedes Foto lässt sich im Editor rückgängig machen.

### Ein Video bearbeiten

Öffne ein Video und wähle **Bearbeiten**:
- **Zuschneiden**: Setze **Anfang** und **Ende**, oder nutze **Anfang hier** und **Ende hier** an der Position des Players (Tasten I und O). **Ausschnitt abspielen** spielt das Ergebnis ab.
- Drehe und spiegle das Video mit **Nach links drehen**, **Nach rechts drehen**, **Horizontal spiegeln** und **Vertikal spiegeln**.
- **Ton entfernen** unter **Ton**.

Die Bearbeitung wird angewendet, wenn du das Video exportierst.

## Exportieren

imgstow schreibt jeden Export in einen neuen Ordner. Auf einem Server liegt
dieser Ordner auf dem Serverrechner, in einem seiner Medienordner. Er muss
ausserhalb der Ordner der Mediathek liegen.

### Bearbeitete Fotos exportieren

1. Wähle Fotos aus und wähle in der Detailspalte **Fotos exportieren…** oder im Editor **Exportieren…**.
2. Wähle das **Format**: **JPEG**, **PNG (verlustfrei)**, **TIFF (verlustfrei)** oder **WebP**.
3. Wähle die **Grösse** (**Volle Grösse**, eine lange Kante oder **Eigene…**) und, wo es passt, die **Qualität** oder **16 Bit pro Kanal**.
4. Entscheide, ob du **Bewertung, Stichwörter und Aufnahmezeit als XMP-Datei neben jedem Bild** schreiben willst und ob du den **Aufnahmeort (GPS) mitgeben** willst.
5. Gib den Ordner ein und wähle **Exportieren**.

Farben werden nach sRGB umgewandelt. Bilder werden nie vergrössert. Ein neuer
Ordner `imgstow-photos-…` enthält die Ergebnisse.

### Videos exportieren

1. Wähle Videos aus und wähle **Videos exportieren…**.
2. Wähle das **Format**: **MP4 (H.264, AAC)**, **WebM (VP9, Opus)** oder **WebM (AV1, Opus)**. imgstow bietet nur an, was dein FFmpeg erzeugen kann.
3. Wähle **Grösse**, **Qualität** und **Ton behalten**.
4. Wähle **Exportieren**.

Jedes Video wird mit seiner Bearbeitung umgewandelt. Fehlgeschlagene Videos
lassen sich erneut versuchen.

### Die Ordnung einer Mediathek exportieren

**Exportieren…** in der Seitenleiste schreibt die Ordnung in einen Ordner
`imgstow-export-…`:
- Bewertungen, Favoriten, Auswahl und Ablehnung, Schlagwörter, Alben und Smart-Alben;
- Aufnahmezeit, technische Daten und jeder Speicherort einer Datei mit ihrer Prüfsumme;
- die Bearbeitungen jedes Fotos und Videos (seit 0.1.0-beta.0);
- JSON, CSV und ein XMP-Sidecar pro Datei, für andere Programme.

Optionen:
- **Medien im Papierkorb einschliessen**.
- **Originale einschliessen (Vollexport)**: Kopiert jedes Foto und Video in den Export und prüft jede Kopie anhand ihrer Prüfsumme. Du brauchst so viel freien Platz, wie die Mediathek belegt.

Das Format ist in [export-v1.md](../formats/export-v1.md) dokumentiert.

### Einen Export auf eine Mediathek anwenden

Du kannst die Ordnung eines Exports in eine Mediathek übernehmen, die dieselben
Fotos enthält, zum Beispiel nach einer Neuinstallation.
1. Wähle **Exportieren…** und dann **Export anwenden…**.
2. Wähle den **Export-Ordner** (den mit `manifest.json`).
3. Wähle unter **Bewertungen, Favoriten und Auswahl** entweder **Nur wo diese Mediathek keine hat (empfohlen)** oder **Aus dem Export übernehmen und die dieser Mediathek ersetzen**.
4. Wähle **Vorschau zeigen**, prüfe sie und wähle **Anwenden**.

Medien werden anhand ihres Inhalts gefunden, auch nach Umbenennen und
Verschieben. Nichts wird entfernt.

## Konten, Rollen und Teilen

Die Desktop-App hat keine Konten: Wer dein Benutzerkonto auf dem Computer
nutzt, nutzt deine Mediathek. Dieses Kapitel gilt für Server und das
Cloud-Profil.

### Konten (Server-Administratoren)

Unter **Einstellungen → Konten** kann ein Server-Administrator:
- mit **Konto hinzufügen** ein Konto mit **Name**, **Benutzername** und **Passwort** anlegen, wahlweise als **Administrator**;
- ein Konto **Aktivieren** oder **Deaktivieren**;
- **Zum Administrator machen** oder **Administratorrechte entfernen**;
- **Passwort setzen** für jemanden, der seines vergessen hat;
- **Überall abmelden**.

Ein Server-Administrator verwaltet Konten, nicht Fotos. Um eine Mediathek zu
sehen, muss er wie alle anderen Mitglied sein.

### Dein eigenes Konto

Unter **Einstellungen → Konto** kannst du **Passwort ändern** und sehen,
**Wo du angemeldet bist**. **Dort abmelden** beendet eine Sitzung auf einem
anderen Gerät.

### Personen in einer Mediathek

Jede Mediathek hat Mitglieder mit je einer Rolle:

| Rolle | Darf |
| --- | --- |
| **Betrachter** | ansehen, eigene Sterne und Favoriten setzen, exportieren |
| **Bearbeiter** | zusätzlich importieren, ordnen, bearbeiten und in den Papierkorb verschieben |
| **Administrator** | zusätzlich Speicher, Scan-Regeln, Papierkorb, Links zum Teilen und Personen verwalten |

Wer eine Mediathek anlegt, ist ihr Administrator. Unter **Einstellungen →
Personen in dieser Mediathek** nutzt ein Administrator **Person hinzufügen**
(per Benutzername), ändert die **Rolle** oder wählt **Entfernen**. Alle können
**Mediathek verlassen**. Eine Mediathek behält immer mindestens einen
Administrator.

### Ein Album per Link teilen

Administratoren einer Mediathek können ein Album Personen ohne Konto zeigen.
1. Öffne das Album und wähle seine Schaltfläche **{name} bearbeiten**.
2. Stelle unter **Links zum Teilen** **Gültig für Tage (1 bis 365)** ein.
3. Schalte wahlweise **Speichern der Bilder erlauben** und **Aufnahmeorte zeigen** ein.
4. Wähle **Link erstellen** und dann **Kopieren**.

Die Adresse wird nur einmal angezeigt. Wer sie hat, sieht das Album: nur
Bilder, nur lesend, ohne Dateinamen, Schlagwörter oder Bewertungen.
Gespeicherte Bilder sind Vorschauen von höchstens 2048 Pixeln ohne Metadaten;
Originale verlassen die Mediathek nie über einen Link. Wähle **Widerrufen**, um
einen Link sofort zu beenden.

## Zwischen Speichern verschieben und kopieren

Hast du mindestens einen verwalteten Ordner oder verwalteten Bucket, kannst du
Medien dorthin kopieren.

1. Wähle Medien aus und wähle in der Detailspalte **In Speicher kopieren…**, oder wähle in der Seitenleiste **Speicher kopieren…** für alles in einem Speicher.
2. Wähle unter **Kopieren nach** das Ziel.
3. Wähle unter **Danach** **Originale dort behalten (zweite Kopie)** oder **Originale dort löschen (verschieben)**.
4. Wähle **Vorbereiten**, prüfe die Zahlen und wähle **Starten**.

Jede Kopie wird mit der Prüfsumme im Katalog verglichen. Ein Verschieben
löscht die Quelle nur in verwaltetem Speicher, nur nachdem die Kopie geprüft
ist und nur, wenn sich die Datei nicht geändert hat. Referenzierte Ordner
werden nie verändert: Ihre Medien behalten beide Kopien. Eine unterbrochene
Übertragung lässt sich fortsetzen.

### Medien offline verfügbar halten

Medien auf einem NAS, einem Laufwerk oder in einem Bucket können sichtbar
bleiben, während dieser Speicher nicht erreichbar ist.
- Wähle Medien aus und wähle **Offline verfügbar halten**, oder öffne ein Album und wähle **Dieses Album offline verfügbar halten**. Medien, die später zum Album kommen, werden ebenfalls offline gehalten.
- **Nicht mehr offline halten** beendet das.
- **Einstellungen → Offline-Kopien und Speicher** zeigt, was gespeichert ist und wie viel Platz frei ist, und bietet **Jetzt abgleichen**.

Die Kopien liegen auf dem Rechner, auf dem imgstow läuft: bei der Desktop-App
auf deinem Computer, bei einem Server auf dem Serverrechner.

## Sicherung

Die Sicherung von imgstow speichert den **Katalog**: Mediatheken, Ordner und
Buckets, Bewertungen, Schlagwörter, Alben, Smart-Alben, Bearbeitungen,
Presets, Konten, Mitglieder, Links zum Teilen und Einstellungen. Deine Fotos
und Videos speichert sie **nicht**. Die sicherst du selbst, mit den Werkzeugen
deiner Festplatte, deines NAS oder deines Speicheranbieters.

### Eine Sicherung erstellen

1. Öffne **Einstellungen → Sicherung**. Auf einem Server sehen das nur Server-Administratoren.
2. Gib den **Ordner für die Sicherung** ein.
3. Wähle **Jetzt sichern**.

imgstow schreibt einen neuen Ordner `imgstow-backup-…`, prüft ihn und zeigt
Grösse, Zeilen und Prüfsumme. Du kannst weiterarbeiten, während die Sicherung
läuft.

Wohin Sicherungen dürfen:
- **Desktop-App:** in jeden lokalen Ordner. Wähle einen Ordner auf einer anderen Festplatte.
- **Server:** in einen Ordner innerhalb eines Sicherungsordners (`--backup-root`) oder eines Medienordners des Servers.

Nicht enthalten: S3-Zugangsdaten (gib sie nach einer Wiederherstellung erneut
ein) und Sitzungen (alle melden sich neu an). imgstow verschlüsselt
Sicherungen nicht und löscht alte nie.

Bewahre drei Kopien auf zwei Arten von Speicher auf, eine davon an einem
anderen Ort (3-2-1). In [backup.md](../operations/backup.md) steht, wie du
Sicherungen prüfst, Sicherungen planst und PostgreSQL sicherst.

### Die Mediathek prüfen

**Einstellungen → Mediathek-Prüfung** vergleicht die Mediathek mit ihren
Ordnern und meldet fehlende, geänderte und unbekannte Dateien sowie Ordner,
die nicht erreichbar sind. Schalte **Auch Dateiinhalte vergleichen (liest jede
Datei; langsam)** ein, um beschädigte Dateien zu finden. Wähle **Jetzt
prüfen**. Die Prüfung liest nur; zu jedem Befund gibt es einen Hinweis.

## Wiederherstellung

Eine Wiederherstellung erzeugt einen Katalog aus einer Sicherung. Sie
überschreibt nie einen bestehenden Katalog. Sie prüft die Sicherung zuerst und
bricht ohne Rückstände ab, wenn etwas nicht stimmt. Eine Sicherung aus einem
neueren imgstow wird abgelehnt: Installiere zuerst dieselbe oder eine neuere
Version.

### Die Desktop-App wiederherstellen

1. Beende imgstow.
2. Benenne den Datenordner der App um, zum Beispiel in `imgstow.desktop-old`:
   - Linux: `~/.local/share/imgstow.desktop`
   - Windows: `%APPDATA%\imgstow.desktop`
   - macOS: `~/Library/Application Support/imgstow.desktop`
3. Prüfe die Sicherung in einem Terminal und stelle sie dann wieder her. Die App schreibt einen Bericht in die Datei, die du angibst:

   ```sh
   imgstow-desktop --check-backup <backup folder> check.json
   imgstow-desktop --restore <backup folder> restore.json
   ```

   Unter Windows startest du das Programm aus `C:\Program Files\imgstow\imgstow-desktop.exe`, unter macOS aus `/Applications/imgstow.app/Contents/MacOS/imgstow-desktop`.
4. Starte imgstow.
5. Mach die Originale unter denselben Pfaden wie vorher verfügbar.
6. Gib für jeden S3-Speicher die Zugangsdaten erneut ein (siehe [S3-Speicher](#zugangsdaten-erneut-eingeben)).
7. Scanne die Ordner und führe die **Mediathek-Prüfung** aus.

Behalte den alten Ordner, bis die wiederhergestellte App funktioniert.

### Einen Server wiederherstellen

Der Server stellt mit `imgstow-server restore` in einen neuen, leeren
Datenordner (oder eine leere PostgreSQL-Datenbank) wieder her; danach melden
sich alle neu an. Die Schritte, auch für Docker, stehen in
[backup.md](../operations/backup.md#restoring).

## Portabilität: imgstow verlassen oder die Installation umziehen

Deine Fotos und Videos bleiben jederzeit gewöhnliche Dateien in deinen Ordnern
und Buckets. imgstow fügt referenzierten Ordnern nichts hinzu.

### Alles in ein anderes Programm mitnehmen

1. Wähle **Exportieren…** und schalte **Originale einschliessen (Vollexport)** ein.
2. Wähle **Exportieren**.

Der Exportordner enthält jedes Original, geprüft anhand seiner Prüfsumme, dazu
deine Ordnung als JSON, CSV und XMP-Sidecars, die andere Fotoprogramme lesen
(Bewertung, Stichwörter, Aufnahmezeit). Favoriten, Markierungen und Alben
stehen im eigenen XMP-Namensraum von imgstow und in den JSON-Dateien. Das
Format ist in [export-v1.md](../formats/export-v1.md) dokumentiert.

### Auf einen anderen Computer oder Server umziehen

**Mit einem Vollexport** (funktioniert zwischen Desktop, Server und Cloud):
1. Erstelle auf der alten Installation einen Vollexport.
2. Kopiere den Exportordner auf den neuen Rechner. Auf einem Server legst du ihn in einen Medienordner.
3. Wähle auf der neuen Installation **Importieren…** und wähle den Exportordner. imgstow erkennt ihn als **imgstow-Export von «{name}»**.
4. Starte den Import. Kopiert werden nur Originale, die im Export mit der richtigen Prüfsumme aufgeführt sind. Bewertungen, Schlagwörter, Alben, Smart-Alben und Bearbeitungen werden danach angewendet; Medien aus dem alten Papierkorb werden ausgelassen.

**Mit einer Sicherung** (gleiche Art von Installation, gleiche Pfade): Stelle
die Sicherung auf dem neuen Rechner wieder her und mach die Originale unter
denselben Pfaden verfügbar. Siehe [Wiederherstellung](#wiederherstellung).

### Was ein Export nicht mitnimmt

- den Bearbeitungsverlauf (Rückgängig und Wiederherstellen) und unbearbeitete Varianten;
- die eigenen Sterne und Favoriten jedes Kontos (exportiert werden nur die gemeinsamen Markierungen der Mediathek);
- Bearbeitungs-Presets (exportiere sie im Editor als Dateien);
- Konten, Mitglieder und Links zum Teilen (die sind in der Sicherung).

## Einstellungen

**Einstellungen** in der oberen Leiste enthält:
- **Konto**, **Konten** und **Personen in dieser Mediathek** (auf einem Server);
- **Sicherung**;
- **Server** (nur Desktop-App);
- **Darstellung**: **System**, **Hell** oder **Dunkel**;
- **Sprache**: **Automatisch**, English oder Deutsch (Schweiz);
- **Vorschaugrösse** und **Ansicht zurücksetzen**;
- **Karte**;
- **Leistung**: Worker, Cache-Nutzung und Zeiten;
- **Offline-Kopien und Speicher**, im Cloud-Profil zusätzlich **Speicher dieses Dienstes**;
- **Mediathek-Prüfung**;
- die Lizenz und ein Link zum **Quellcode**.

## Tastenkürzel

Diese Tasten wirken, wenn kein Textfeld den Fokus hat.

**Raster**

| Taste | Aktion |
| --- | --- |
| Pfeiltasten, Bild auf, Bild ab, Pos1, Ende | Auswahl bewegen |
| Shift + Pfeiltasten | Bereich auswählen |
| Ctrl+A (Cmd+A) | Alles in der Ansicht auswählen |
| Esc | Auswahl aufheben |
| Enter | Betrachter öffnen; bei zwei ausgewählten Medien diese vergleichen |
| 0–5 | Bewertung setzen |
| F | Favorit ein oder aus |
| P / X / U | Auswahl / Ablehnung / ohne Markierung |
| Entf oder Rücktaste | In den Papierkorb (im Papierkorb: endgültig entfernen) |

**Betrachter**

| Taste | Aktion |
| --- | --- |
| Pfeil links / rechts | Vorheriges / nächstes Medium |
| Pos1 / Ende | Erstes / letztes Medium |
| + / - | Vergrössern / verkleinern |
| 0 | Bild wieder einpassen |
| F | Vollbild |
| S | Diashow starten oder anhalten |
| M | Bewegung eines Live Photo oder Motion Photo abspielen |
| E | Bearbeiten |
| Esc | Vollbild verlassen, dann Betrachter schliessen |

**Editoren**

| Taste | Aktion |
| --- | --- |
| Ctrl+Z (Cmd+Z) | Rückgängig |
| Ctrl+Y (Cmd+Y) | Wiederherstellen |
| `\` (halten) | Original zeigen (Fotos) |
| I / O | Anfang / Ende des Ausschnitts setzen (Videos) |
| Esc | Editor schliessen |

**Karte:** Pfeiltasten verschieben die Karte, + und - zoomen. **Suchen:** Enter
sucht, Esc leert.

## Fehlerbehebung

### Fotos zeigen keine Vorschau

Fehlen libvips oder FFmpeg, zeigt die Seitenleiste **Medienwerkzeuge** und
sagt, was ohne das jeweilige Werkzeug nicht geht. Installiere sie wie in
[desktop.md](../operations/desktop.md) beschrieben und starte imgstow neu. Um
zu sehen, was die App findet, führe `imgstow-desktop --self-test report.json`
aus.

Der Betrachter zeigt **Keine Vorschau** für eine Datei, die er nicht anzeigen
kann, und der Editor sagt, warum. Eine einzelne Datei ohne Vorschau ist vielleicht beschädigt oder in einem
Format, das dein libvips nicht lesen kann. HEIC braucht ein libvips mit libheif
und einen HEVC-Decoder. RAW-Dateien werden katalogisiert, ihre Dekodierung ist
aber nicht geprüft. Siehe die
[Unterstützungsmatrix](../formats/support-matrix.md).

### Ein Video lässt sich nicht abspielen

- **Dieses Video kann nicht abgespielt werden: Für {codecs} ist kein Decoder installiert.** Deinem FFmpeg fehlt der Decoder. Installiere ein vollständigeres FFmpeg.
- **Dieses Video braucht eine umgewandelte Kopie, um hier abgespielt zu werden.** Wähle **Umwandeln**.
- **Das Video konnte nicht umgewandelt werden: {error}**. Wähle **Erneut versuchen** oder sieh unter **Probleme anzeigen** nach dem Grund.

### Ein Ordner erscheint offline oder seine Medien als nicht verfügbar

Schliesse das Laufwerk oder die Freigabe an und scanne den Ordner erneut. Ist
an derselben Stelle ein anderes Laufwerk eingebunden, bemerkt imgstow das und
verwechselt sie nicht (**Anderer Ordner an dieser Stelle** in der
**Mediathek-Prüfung**).

### Dateien fehlen oder wurden geändert

Führe **Einstellungen → Mediathek-Prüfung** aus. Fehlende Dateien stellst du
aus einer Sicherung wieder her, oder du scannst den Ordner, um sie als fehlend
zu vermerken. Bei geänderten Dateien scanne den Ordner erneut.

### Ein S3-Speicher lässt sich nicht lesen

Häufige S3-Fehler werden beim Hinzufügen eines Buckets in einfachen Worten
erklärt. Ein falscher Schlüssel, ein fehlender Bucket und ein nicht
erreichbarer Dienst ergeben verschiedene Meldungen. Gib nach einer
Wiederherstellung die Zugangsdaten erneut ein.

### «Diese Seite passt nicht zum imgstow-Server»

Webseite und Server haben verschiedene Versionen. Lade die Seite neu. Hilft das
nicht, aktualisiere den älteren der beiden.

### «Der Server ist nicht erreichbar»

Du siehst, was schon geladen ist, aber nichts lässt sich ändern, bis der
Server zurück ist. Prüfe den Server und dein Netzwerk und lade dann neu.

### Zu viele Anmeldeversuche

Nach mehreren falschen Passwörtern wird ein Konto für ein paar Minuten
gesperrt. Warte und versuche es dann erneut. Ein Administrator kann für dich
**Passwort setzen**.

### Der Einrichtungscode ist nicht gültig

Verwende den neuesten Link, den der Server ausgegeben hat. Jeder Start ohne
Administrator gibt einen neuen Code aus, ausser der Server hat einen festen
erhalten.

### Fehlermeldungen

Auf Deutsch beginnt eine Fehlermeldung mit einem deutschen Satz. Danach folgt
die genaue Meldung des imgstow-Dienstes auf Englisch, damit du sie in einer
Meldung an das Projekt zitieren kannst. Meldungen von Jobs und Scan-Problemen
sind englisch.

### Etwas wurde anderswo geändert

Ändern zwei Personen dasselbe Medium, Album oder dieselbe Bearbeitung, zeigt
imgstow den aktuellen Stand und fragt nach, bevor es deine Änderung anwendet.
Nichts wird stillschweigend überschrieben.

### Ein Job meldet Probleme

Wähle **Probleme anzeigen** in der Statusleiste oder öffne den
**Job-Verlauf**. Jedes Problem nennt die Datei und den Grund.

## Grenzen dieser Beta

**Installation und Plattformen**
- Windows und macOS sind eine frühe Beta. Die Installationsprogramme sind weder signiert noch notarisiert, deshalb warnen Windows SmartScreen und macOS Gatekeeper.
- Unter Windows prüft imgstow vor Importen und Exporten nicht den freien Speicherplatz.
- Netzlaufwerke unter macOS und verbundene Laufwerke unter Windows werden nicht als Netzwerkspeicher erkannt. Leg den Katalog auf eine lokale Festplatte.
- Eine Sicherung prüfen und wiederherstellen geht nur mit Befehlen im Terminal; in der App gibt es dafür keine Schaltfläche.

**Medien**
- RAW-Formate werden katalogisiert; die Dekodierung ist für keine Kamera geprüft.
- HEIC hängt davon ab, wie dein libvips gebaut wurde. Die Werkzeuge, die unter Windows und macOS mitkommen, zeigen weder HEIC-Fotos noch HEVC-Videos, die üblichen Formate von iPhones; [desktop.md](../operations/desktop.md) beschreibt, wie du sie ergänzt.
- Animierte GIFs zeigen ihr erstes Bild.
- Motion Photos in HEIF und im Trailer-Format von Samsung erscheinen als Standbilder.
- Andere Videoformate als MP4, MOV, WebM, MKV und AVI werden nicht gelesen.

**Import**
- Kein direkter Import aus der Mediathek von Apple Fotos; nutze einen Export mit XMP-Sidecars.
- Kein Google Photos Picker; nutze Google Takeout.
- Keine direkte Verbindung zu Handys und Kameras (MTP/PTP); nutze den Ordner, den dein System anbietet.

**Konten und Server**
- Kein zweiter Faktor für Konten. Wer den Namen eines Kontos kennt, kann es mit falschen Passwörtern für 15 Minuten sperren.
- imgstow begrenzt fehlgeschlagene Anmeldungen, Einrichtungscodes und Links zum Teilen, im Remote-Modus zudem die Anfragen jeder Client-Adresse (standardmässig 3000 pro Minute). Eine Flut von vielen Adressen hält das nicht auf: Ein Server, der aus dem Internet erreichbar ist, gehört weiterhin hinter einen Reverse Proxy (siehe [server.md](../operations/server.md)).
- Die Desktop-App kann die Medien eines Servers nicht offline auf deinem Computer halten.
- Das Cloud-Profil läuft nur als lokale Testumgebung. Einen Mandanten zu löschen ist nicht möglich.

**Datenschutz und Daten**
- imgstow verschlüsselt weder Katalog noch Caches noch Sicherungen. Leg sie auf eine verschlüsselte Festplatte.
- Exporte enthalten absolute Pfade und GPS-Positionen; ein Vollexport enthält jedes Foto. Behandle sie wie die Fotos selbst.
- Der Bearbeitungsverlauf, unbearbeitete Varianten und die eigenen Sterne und Favoriten jedes Kontos werden nicht exportiert.
- Medienwerkzeuge laufen mit den Rechten deines Benutzers, ohne Sandbox.
- Es gibt keine Gesichts- oder Personenerkennung.
- Auf Handys sind Editor und Karte noch nicht an kleine Bildschirme angepasst.

Die vollständige Liste der bekannten Risiken steht im
[Sicherheitsreview](../security/review-m7.md).
