# DynamoDB

## Verbindung herstellen

Wählen Sie ein AWS-Profil und eine Region aus oder geben Sie einen Zugriffsschlüssel ein. Um eine Verbindung zu DynamoDB Local herzustellen, geben Sie als Endpunkt `http://localhost:8000` ein.

## Elemente

Elemente bearbeiten Sie auf die gleiche Weise wie die Zeilen einer [Tabelle](editing). Um ein Attribut hinzuzufügen, klicken Sie auf **Neues Attribut…**. Um ein Attribut zu entfernen, leeren Sie die zugehörige Zelle.

: Sie können bis zu 100 Elemente auf einmal übernehmen. Schlüsselattribute können nicht geändert werden.

## Konsole

Abfragen in der Konsole werden in PartiQL geschrieben.

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

Enthält die Bedingung weder den Schlüssel der Tabelle noch den eines Index, liest DynamoDB die ganze Tabelle. In diesem Fall stellt AWS Ihnen alle gelesenen Daten in Rechnung.

Die Größe, die Indizes und die Kapazität der Tabellen können Sie im [Serverstatus](status) einsehen.
