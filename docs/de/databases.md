# Unterstützte Datenbanken

Bei allen unterstützten Datenbanken können Sie Daten anzeigen und bearbeiten, Abfragen ausführen, Diagramme erstellen und Daten exportieren. Welche weiteren Funktionen verfügbar sind, hängt von der Datenbank ab und ist in der folgenden Tabelle aufgeführt. Informationen zu [MongoDB](mongodb), [Redis](redis) und [DynamoDB](dynamodb) finden Sie auf den jeweiligen Seiten.

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | DuckDB | ClickHouse | SQL Server | Oracle |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| [Ausgeführte Änderungen zurücknehmen](safe-changes#undo) | ja | ja | | ja | ja | ja | | ja | ja |
| [Gemessene Ausführungspläne](plans#measure) | ja | ja | | ja | | ja | | ja | |
| [Debugger](debugger) | ja | | | | | | | | |
| [Tabellen im Dialog ändern](schemas) | ja | ja | teilweise | ja | ja | ja | teilweise | ja | ja |
| [ER-Diagramme](diagrams) | ja | ja | ja | ja | ja | ja | ja | ja | ja |
| [Struktur vergleichen](compare#structure) | ja | ja | | ja | ja | ja | | ja | ja |
| [SQL-Dateien als Datenquelle](data-sources#sql-files) | ja | ja | teilweise | ja | ja | ja | ja | ja | ja |
| [Dumps](import-export#dumps) | ja | ja | | ja | ja | ja | | ja | ja |
| [Testdaten](test-data) | ja | ja | | ja | ja | ja | ja | ja | ja |
| [In Daten suchen](search#in-data) | ja | ja | ja | ja | ja | ja | ja | ja | ja |
| [Datenbankprüfung](check) | ja | ja | | ja | ja | | | ja | ja |
| [Benutzer und Berechtigungen](permissions) | ja | ja | | ja | | | | ja | |
| [Sperren](status#locks) | ja | ja | ja | ja | | | | ja | ja |
| [Verbundene Datenquellen](data-sources#joined) | ja | ja | ja | ja | ja | ja | ja | ja | ja |

## Getestete Versionen

ripgrip wird mit PostgreSQL 17, CockroachDB 25.4, ClickHouse 24.8 bis 26.12, MySQL 8.4, MariaDB 10.6 und 11.8, SQL Server 2022, Oracle 21c und 26ai, MongoDB 8, Redis 5 bis 8 und DynamoDB Local getestet.

Die Unterstützung für Redshift basiert auf der Redshift-Dokumentation. Mit einem echten Cluster wurde sie noch nicht getestet.

## DuckDB

DuckDB 2.0 ist in ripgrip enthalten. Wählen Sie eine Datei aus, oder lassen Sie **Datei** leer, um im Arbeitsspeicher zu arbeiten. Tabellen im Arbeitsspeicher werden gelöscht, wenn Sie ripgrip schließen.

: Solange eine DuckDB-Datei in ripgrip geöffnet ist, können andere Programme sie nicht öffnen. Um die Datei gemeinsam mit Programmen zu verwenden, die sie nur lesen, wählen Sie auf der Seite „Optionen“ der Datenquelle **Schreibgeschützt**.

## ClickHouse

ripgrip verbindet sich über HTTP mit ClickHouse, auf Port 8123 oder mit TLS auf Port 8443.

Zeilen können Sie im Tab einer Tabelle bearbeiten. ClickHouse hat keine Transaktionen, daher werden Änderungen einzeln gespeichert. Spalten des Sortierschlüssels und Zeilen, die mehrfach vorkommen, lassen sich nicht ändern.

: ClickHouse-Versionen vor 26.3 zeigen gespeicherte Zeiten in der Zeitzone des Servers an, auch wenn Sie in den Optionen eine andere **Zeitzone** auswählen.

## Oracle

ripgrip verbindet sich ohne Oracle-Client mit Oracle 12 oder neuer. Der enthaltene Treiber von Oracle ist noch eine Betaversion.

Geben Sie unter **Dienst** den Dienstnamen oder die SID ein. Um sich als Administrator anzumelden, geben Sie einen Benutzer wie `sys as sysdba` ein.

Oracle committet die Transaktion bei jeder Änderung der Struktur. Solche Änderungen lassen sich daher nicht zurückrollen.

Für den [Serverstatus](status) braucht der Benutzer das Recht `SELECT ANY DICTIONARY` oder die Rolle `SELECT_CATALOG_ROLE`.

: Auf Servern vor Version 23 kann eine Abfrage eine Funktion aufrufen, die Daten ändert, auch wenn die Datenquelle **Schreibgeschützt** ist.

## Authentifizierung

Sie können sich mit Benutzername und Passwort anmelden. Wenn der Server es unterstützt, können Sie auch ein Zertifikat verwenden. Verbindungen über SSH sind für alle Datenbanken verfügbar.

Für SQL Server können Sie auf der Seite „Optionen“ der Datenquelle unter **Anmeldung** auch eine der folgenden Methoden auswählen:

- **Azure CLI**: das Microsoft-Entra-Konto, mit dem Sie bei `az` angemeldet sind
- **Browser (Entra ID)**: ein Microsoft-Entra-Konto, das Sie im Browser auswählen. Erfordert die Client-ID einer App mit dem Umleitungs-URI `http://localhost`
- **Dienstprinzipal**: eine App in Microsoft Entra mit ihrer Client-ID und ihrem Clientgeheimnis
- **Windows-Konto**: das Konto des aktuellen Benutzers, unter Windows
- **Kerberos**: das Ticket von `kinit`, unter macOS und Linux

Die Anmeldung mit Microsoft Entra und mit dem Windows-Konto wurde noch nicht mit Azure SQL oder in einer echten Windows-Domäne getestet.

Die IAM-Authentifizierung für RDS und Redshift wird nicht unterstützt.
