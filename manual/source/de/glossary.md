# Glossar
Begriffe aus diesem Handbuch und aus ripgrip.

Anweisung #statement
: Ein vollständiger SQL-Befehl bis zum Semikolon.

Ausführungsplan #plan
: Die Schritte, mit denen ein Server eine Abfrage beantwortet. Siehe [Ausführungspläne](plans).

Datenquelle #data-source
: Eine gespeicherte Verbindung zu einer Datenbank. Siehe [Datenquellen](data-sources).

DDL #ddl
: Das SQL, mit dem eine Tabelle, View oder ein anderes Objekt erstellt wird. Steht für „Data Definition Language“.

Dialekt #dialect
: Die Art von SQL, die eine Datenbank spricht. ripgrip richtet sich dabei nach der Datenquelle.

Hinzugefügter Ordner #attached-folder
: Ein Ordner auf Ihrem Rechner, der im Panel [Dateien](files#folders) steht.

Konsole #console
: Ein SQL-Text, der zu einer Datenquelle gehört und von selbst gespeichert wird. Siehe [Abfragekonsole](console).

MCP #mcp
: Model Context Protocol. Darüber benutzen KI-Werkzeuge andere Programme. Siehe [MCP-Server](mcp).

Offene Änderungen #pending-changes
: Änderungen in einer Tabelle, die Sie noch nicht [übernommen](editing#submit) haben.

Parameter #parameter
: Eine Lücke in einer Abfrage, etwa `:name`, nach der ripgrip [beim Ausführen](console#parameters) fragt.

Schema #schema
: Eine benannte Gruppe von Tabellen in einer Datenbank. In MySQL sind Schema und Datenbank dasselbe.

Sitzung #session
: Eine einzelne Verbindung zum Server, mit eigenen Einstellungen, temporären Tabellen und eigener Transaktion.

Sperre #lock
: Was eine Sitzung auf einer Tabelle oder Zeile hält, damit andere sie nicht gleichzeitig ändern. Siehe [Sperren](status#locks).

Transaktion #transaction
: Mehrere Anweisungen, die zusammen wirksam werden oder gar nicht.

Übernehmen #submit
: Alle offenen Änderungen in die Datenbank schreiben.

Verbundene Datenquelle #joined-data-source
: Eine Datenquelle, die [in einer Abfrage](data-sources#joined) aus mehreren anderen liest.

Virtueller Fremdschlüssel #virtual-foreign-key
: Eine Verknüpfung zwischen zwei Tabellen, die [nur ripgrip kennt](tables#follow).

Vorlage #template
: Ein Stück SQL mit Lücken, das Sie über [einen kurzen Namen](editor#templates) einfügen.
