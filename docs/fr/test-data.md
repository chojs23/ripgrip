# Données de test

where: Clic droit sur une table > Générer des données de test
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, Oracle, SQLite, DuckDB, ClickHouse

Vous pouvez ajouter des données de test générées à une table. Ces données respectent les types et les contraintes des colonnes.

![Les valeurs pour chaque colonne d’une table](test-data)

Le type de valeur, par exemple un nom, une adresse e-mail, une ville ou une date, est sélectionné automatiquement d’après le nom de la colonne. Pour chaque colonne, vous pouvez modifier le type de valeur et le pourcentage de valeurs NULL. Les noms peuvent être générés en anglais ou en coréen.

Les colonnes de clé étrangère sont remplies avec des valeurs qui existent dans la table référencée. Si cette table est vide, ajoutez-y d’abord des données. Dans les colonnes uniques, aucune valeur n’est répétée.

: Vous pouvez ajouter jusqu’à 1 000 000 de lignes à la fois. Toutes les lignes sont ajoutées dans une seule transaction. Par conséquent, si une contrainte `CHECK` ou un trigger provoque une erreur, aucune ligne n’est ajoutée.
