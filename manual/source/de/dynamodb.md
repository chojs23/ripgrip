# DynamoDB
Tabellen und Elemente, dazu PartiQL in der Konsole.

## Verbinden

Wählen Sie das Profil aus Ihrer AWS-Konfiguration und die Region, oder geben Sie einen Zugriffsschlüssel ein. Für DynamoDB Local ist der Endpunkt `http://localhost:8000`.

## Elemente

Elemente bearbeiten Sie wie die Zeilen einer [Tabelle](editing). **Neues Attribut…** fügt ein Attribut hinzu. Setzen Sie eine Zelle auf leer, wird das Attribut entfernt.

: Auf einmal werden höchstens 100 Elemente übernommen. Die Attribute des Schlüssels lassen sich nicht ändern.

## Konsole

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

Steht in der Bedingung weder der Schlüssel der Tabelle noch ein Index, liest DynamoDB die ganze Tabelle, und Sie bezahlen dafür.

Der [Status](status) zeigt die Tabellen mit Größe, Indizes und Kapazität.
