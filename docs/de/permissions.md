# Benutzer und Berechtigungen

## Berechtigungen für Tabellen und Schemas
where: Rechtsklick auf eine Tabelle oder ein Schema > Berechtigungen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Sie können Benutzern und Rollen Berechtigungen für eine Tabelle oder ein Schema erteilen.

1. Wählen Sie links einen Benutzer oder eine Rolle aus.
2. Aktivieren Sie die Berechtigungen, die Sie erteilen möchten. Um eine Berechtigung zu entziehen, deaktivieren Sie das zugehörige Kontrollkästchen.
3. Prüfen Sie das SQL unten und klicken Sie auf **Anwenden**.

![Die Berechtigungen der Rolle reporting für orders](permissions)

Wenn ein Benutzer eine Berechtigung durch eine Rolle, über das Schema oder als Eigentümer erhält, wird die Herkunft daneben angezeigt.

## Benutzer und Rollen
where: Rechtsklick auf eine Datenquelle > Benutzer und Rollen

Sie können Benutzer erstellen, Passwörter ändern und Rollen zuweisen.

: Berechtigungen für einzelne Spalten werden nicht angezeigt. Benutzer können nicht umbenannt werden. Wenn Sie das Passwort des Benutzers ändern, mit dem sich eine Datenquelle anmeldet, müssen Sie es auch in der Datenquelle ändern.
