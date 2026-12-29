# Benutzer und Berechtigungen
Sehen und ändern, wer was darf.

## Berechtigungen für ein Objekt
where: Rechtsklick auf eine Tabelle oder ein Schema > Berechtigungen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Wählen Sie links einen Benutzer oder eine Rolle und kreuzen Sie an, was erlaubt ist. Darunter steht das SQL. Vor **Anwenden** passiert nichts.

![Die Berechtigungen der Rolle reporting für orders](permissions)

Eine Berechtigung kann auch von einer Rolle kommen, vom ganzen Schema oder daher, dass jemand Eigentümer ist. Das steht dann daneben.

## Benutzer und Rollen
where: Rechtsklick auf eine Datenquelle > Benutzer und Rollen

Hier legen Sie Benutzer an, ändern ihr Passwort und ordnen sie Rollen zu.

: Berechtigungen für einzelne Spalten werden nicht angezeigt. Benutzer lassen sich nicht umbenennen. Wenn Sie das Passwort des Benutzers ändern, mit dem Sie sich verbinden, ändern Sie es auch in der Datenquelle.
