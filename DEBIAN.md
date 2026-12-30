# Debian 13 neben Windows, danach richtet Claude alles ein

Für einen PC mit UEFI und Windows 11. Plane etwa zwei Stunden ein.

> **Wichtig:** Bei Schritt 1 und 4 nichts überspringen. Beim Ändern von Partitionen kann etwas
> schiefgehen, auch wenn du alles richtig machst. Getestet habe ich diesen Ablauf mit dem normalen
> Debian nicht. Die Angaben stammen von Debian, aus dem Code des Installers und von Anthropic.

## 1. Dateien sichern

1. Kopiere alles Wichtige auf ein anderes Laufwerk oder in eine Cloud. **Nicht** auf den USB-Stick
   aus Schritt 3, der wird gelöscht.
2. Rechtsklick auf Start, *Terminal (Administrator)*, und dann:

   ```powershell
   manage-bde -status C:
   ```

   Steht dort, dass der Schutz aktiviert ist, öffne https://aka.ms/myrecoverykey und schreibe den
   Wiederherstellungsschlüssel **auf Papier**. Windows fragt vielleicht danach.

## 2. Platz machen

1. Rechtsklick auf Start, *Datenträgerverwaltung*.
2. Rechtsklick auf **C:**, *Volume verkleinern*.
3. Trage `204800` ein. Das sind 200 GB. Debian nimmt davon einen Teil als Auslagerungsspeicher (Swap),
   möglicherweise so viel, wie du Arbeitsspeicher hast.
4. Der neue Bereich muss *Nicht zugeordnet* heißen. Lege dort nichts an.
5. **Zähle jetzt die vorhandenen Partitionen und schreibe die Zahl auf.** Die Datenträgerverwaltung zeigt
   nicht alle an. Diese Zeile im Terminal zeigt alle mit Nummer:

   ```powershell
   Get-Partition | Sort-Object DiskNumber, PartitionNumber
   ```

   Die **höchste Nummer** brauchst du in Schritt 5.
6. Starte Windows einmal neu und prüfe, dass alles geht.

Bietet Windows viel weniger Platz an, dann höre hier auf und frage nach.

## 3. USB-Stick machen

**Dabei wird alles auf dem Stick gelöscht.** Er braucht mindestens 8 GB.

1. Lade [debian-live-13.8.0-amd64-gnome.iso](https://cdimage.debian.org/debian-cd/current-live/amd64/iso-hybrid/debian-live-13.8.0-amd64-gnome.iso)
   (3,6 GB). Geht der Link nicht mehr, gibt es eine neuere Version in
   [diesem Ordner](https://cdimage.debian.org/debian-cd/current-live/amd64/iso-hybrid/): die Datei, die
   auf `amd64-gnome.iso` endet.
2. Prüfe, dass der Download in Ordnung ist:

   ```powershell
   Get-FileHash "$HOME\Downloads\debian-live-13.8.0-amd64-gnome.iso"
   ```

   Bei Version 13.8.0 muss das herauskommen (groß oder klein ist egal). Bei einer neueren steht die
   Zahl in der Datei `SHA256SUMS` im selben Ordner.

   `2135003cc5d324312720ab26161c1546b5e0a1a382d5e1a18bf0092bdeb7ff9c`
3. Lade Rufus von https://rufus.ie und starte es.
4. Wähle den Stick und prüfe zweimal Größe und Buchstabe. Wähle die ISO-Datei.
5. Klicke *Start*. Fragt Rufus nach der Art, nimm den **DD-Image-Modus**.

## 4. Erst ausprobieren

Hier wird nichts auf deine Festplatte geschrieben, solange du keinen Installer startest.

1. Stecke am besten ein Netzwerkkabel ein.
2. Starte neu und drücke dabei mehrmals **F11** (bei MSI). Wähle den Stick, den Eintrag mit „UEFI“.
   Secure Boot kann an bleiben.
3. Wähle den ersten Eintrag, das **Live-System**.
4. Prüfe Bild, Internet (Firefox) und Ton.

Läuft das Bild langsam oder ruckelig, ist das noch kein Problem: Für neue Grafikkarten richtet Claude
später neuere Treiber ein. Bleibt der Bildschirm **schwarz**, dann installiere nicht. Schalte aus und
zieh den Stick ab, Windows startet wie vorher.

Benutze **nicht** das Programm „Install Debian“ im Live-System. Es ist ein anderer Installer als der
in Schritt 5.

## 5. Installieren

1. Starte wieder vom Stick und wähle im Menü den Eintrag **Start installer**.
2. Wähle Sprache, Land und Tastatur.
3. **Root-Passwort: beide Felder leer lassen.** Nur dann darf dein eigener Benutzer das System verwalten.
4. Gib deinen Namen und ein Passwort ein. Merke es dir gut.
5. Wähle bei der Partitionierung genau das hier:

   > **Geführt - den größten freien Speicherbereich verwenden**

   **Niemals** „Geführt - vollständige Festplatte verwenden“, auch nicht mit LVM. Das löscht Windows.
6. Wähle „Alle Dateien auf eine Partition“.
7. Am Ende zeigt der Installer eine Liste der Partitionen, die er formatiert, zum Beispiel
   „Partition 6 auf /dev/nvme0n1 als ext4“. Prüfe sie:
   - **Jede Nummer muss höher sein als die höchste Nummer aus Schritt 2.**
   - Als Art dürfen nur `ext4`, `Swap` und `ESP` vorkommen. `ESP` ist eine kleine neue Startpartition.
     Debian legt sie an, wenn ihm die von Windows zu klein ist.

   Passt etwas nicht, wähle **Nein**, schalte aus und mach ein Foto. Bis hier wurde nichts geändert.
8. Fragt er, ob andere Betriebssysteme ins Startmenü sollen, wähle **Ja**.
9. Warte auf den Neustart und zieh den Stick ab.

## 6. Prüfen, ob beides startet

Beim Start erscheint kurz ein Menü. *Debian* startet von selbst, *Windows Boot Manager* wählst du mit
den Pfeiltasten. Starte beide einmal.

- **Windows fehlt im Menü:** drücke beim Einschalten F11 und wähle *Windows Boot Manager*.
- **Es startet immer Windows:** drücke F11 und wähle *debian*.
- **Windows fragt nach einem Schlüssel:** nimm den aus Schritt 1.

## 7. Claude installieren

Öffne in Debian diese Seite in Firefox, damit du die Befehle kopieren kannst. Öffne dann das *Terminal*
(im Terminal fügst du mit Strg+Umschalt+V ein). Fragt es nach deinem Passwort, siehst du beim Tippen
nichts. Das ist normal.

1. Hilfsprogramme und Anthropics Schlüssel holen:

   ```bash
   sudo apt update && sudo apt install -y curl gnupg git
   sudo curl -fsSLo /usr/share/keyrings/claude-desktop-archive-keyring.asc https://downloads.claude.ai/claude-desktop/key.asc
   gpg --show-keys /usr/share/keyrings/claude-desktop-archive-keyring.asc
   ```

   Es muss genau dieser Fingerabdruck erscheinen, sonst nicht weitermachen:

   `31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE`
2. Claude installieren (die App ist auf Linux noch eine Beta):

   ```bash
   echo "deb [arch=amd64,arm64 signed-by=/usr/share/keyrings/claude-desktop-archive-keyring.asc] https://downloads.claude.ai/claude-desktop/apt/stable stable main" | sudo tee /etc/apt/sources.list.d/claude-desktop.list
   sudo apt update && sudo apt install -y claude-desktop
   ```
3. Das Projekt holen:

   ```bash
   git clone https://github.com/seelenfrieden1/Sandcore.git ~/Sandcore
   ```
4. Starte **Claude**, melde dich an, öffne den Bereich *Code* und wähle den Ordner `Sandcore`.
5. Schicke als erste Nachricht:

   > Ich habe Debian 13 neben Windows installiert. Lies CLAUDE.md und richte meinen PC ein.

Geht die App nicht, funktioniert Claude auch im Terminal: siehe
[Anthropics Anleitung](https://code.claude.com/docs/en/setup).

Dein Passwort gibst du immer selbst im Terminal ein. Schreibe es nie in den Chat.

## Debian wieder entfernen

1. Starte Windows über F11.
2. Lösche in der Datenträgerverwaltung nur die Partitionen, die in Schritt 5 neu dazukamen. Alle, die in
   deiner Liste aus Schritt 2 stehen, bleiben.
3. Rechtsklick auf C:, *Volume erweitern*.
4. Drücke beim Einschalten Entf und setze *Windows Boot Manager* an die erste Stelle.
