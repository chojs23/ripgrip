# DynamoDB

## Verbindung herstellen

Wählen Sie ein AWS-Profil und eine Region aus oder geben Sie einen Zugriffsschlüssel ein. Für DynamoDB Local geben Sie den Endpunkt `http://localhost:8000` ein.

## Elemente

Elemente können Sie wie die Zeilen einer [Tabelle](editing) bearbeiten. Um ein Attribut hinzuzufügen, klicken Sie auf **Neues Attribut**. Um ein Attribut zu entfernen, leeren Sie seine Zelle.

: Sie können bis zu 100 Elemente auf einmal übernehmen. Schlüsselattribute können nicht geändert werden.

## Konsole

In der Konsole wird PartiQL verwendet.

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

Wenn die Bedingung weder den Schlüssel der Tabelle noch den Schlüssel eines Index enthält, liest DynamoDB die ganze Tabelle. AWS stellt alle gelesenen Daten in Rechnung.

Die Größe, die Indizes und die Kapazität der Tabellen finden Sie im [Serverstatus](status).
