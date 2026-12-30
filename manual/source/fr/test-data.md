# Données de test

where: Clic droit sur une table > Générer des données de test
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

Vous pouvez remplir une table avec des lignes générées qui respectent les types de ses colonnes et ses contraintes.

![Les valeurs pour chaque colonne d’une table](test-data)

ripgrip choisit le type de valeur d’après le nom de la colonne, par exemple des noms, des adresses e-mail, des villes ou des dates. Vous pouvez
modifier ce choix pour chaque colonne et définir le pourcentage de valeurs NULL. Les noms peuvent être anglais ou coréens.

Les clés étrangères utilisent les valeurs de lignes existantes. Remplissez donc d’abord la table référencée. Dans les colonnes uniques, ripgrip ne
répète aucune valeur.

: Vous pouvez ajouter jusqu’à 1 000 000 de lignes en une transaction. Si une contrainte `CHECK` ou un trigger refuse une ligne, ripgrip n’ajoute
aucune ligne.
