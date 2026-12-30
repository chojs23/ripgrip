# Glossar

Anweisung #statement
: Ein vollständiger SQL-Befehl, der mit einem Semikolon endet.

Ausführungsplan #plan
: Die Schritte, in denen der Server eine Abfrage ausführt. Siehe [Ausführungspläne](plans).

Datenquelle #data-source
: Eine gespeicherte Verbindung zu einer Datenbank. Siehe [Datenquellen](data-sources).

DDL #ddl
: Data Definition Language. Das SQL, mit dem Tabellen, Views und andere Objekte erstellt werden.

Dialekt #dialect
: Die SQL-Variante, die eine Datenbank verwendet. ripgrip wählt sie anhand des Typs der Datenquelle aus.

Hinzugefügter Ordner #attached-folder
: Ein Ordner auf Ihrem Computer, der im Panel [Dateien](files#folders) angezeigt wird.

Konsole #console
: Ein gespeicherter SQL-Text, der zu einer Datenquelle gehört. Siehe [Abfragekonsole](console).

MCP #mcp
: Model Context Protocol. Ein Protokoll, über das KI-Tools auf andere Programme zugreifen. Siehe [MCP-Server](mcp).

Offene Änderungen #pending-changes
: Änderungen an einer Tabelle, die Sie noch nicht [übernommen](editing#submit) haben.

Parameter #parameter
: Ein Platzhalter in einer Abfrage, zum Beispiel `:name`. Den Wert geben Sie [beim Ausführen der Abfrage](console#parameters) ein.

Schema #schema
: Eine benannte Gruppe von Tabellen in einer Datenbank. In MySQL ist ein Schema dasselbe wie eine Datenbank.

Sitzung #session
: Eine Verbindung zum Server mit eigenen Einstellungen, eigenen temporären Tabellen und einer eigenen Transaktion.

Sperre #lock
: Verhindert, dass andere Sitzungen eine Tabelle oder Zeile gleichzeitig ändern. Siehe [Sperren](status#locks).

Transaktion #transaction
: Eine Gruppe von Anweisungen, die gemeinsam committet oder zurückgerollt werden.

Übernehmen #submit
: Die offenen Änderungen in der Datenbank speichern.

Verbundene Datenquelle #joined-data-source
: Eine Datenquelle, die in einer Abfrage aus [mehreren anderen Datenquellen](data-sources#joined) liest.

Virtueller Fremdschlüssel #virtual-foreign-key
: Eine Verknüpfung zwischen zwei Tabellen, die [nur in ripgrip](tables#follow) gespeichert ist.

Vorlage #template
: Ein Stück SQL mit Platzhaltern, das Sie über [seinen Namen](editor#templates) einfügen.
