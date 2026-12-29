# Données de test
Remplit une table de lignes inventées qui respectent ses types et ses règles.

where: Clic droit sur une table > Générer des données de test
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

![Les valeurs pour chaque colonne d’une table](test-data)

ripgrip devine d’après le nom d’une colonne ce qu’elle doit contenir : noms, e-mails, villes, dates. Corrigez là où il se trompe, et fixez la part de
valeurs NULL. Les noms peuvent être anglais ou coréens.

Les clés étrangères pointent vers des lignes existantes : remplissez donc les clients avant les commandes. Les colonnes uniques le restent.

: Jusqu’à 1 000 000 de lignes à la fois, en une transaction. Des contraintes `CHECK` complexes et des triggers peuvent refuser les lignes. Aucune n’est
alors ajoutée.
