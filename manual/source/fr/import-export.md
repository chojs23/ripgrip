# Import et export

## Export de lignes
where: Bouton avec une flèche, au-dessus d’une table ou d’un résultat

Choisissez un format et un fichier. ripgrip exporte toutes les lignes de la requête, y compris celles qu’il n’a pas encore chargées. Les formats sont
CSV, TSV, Excel, JSON, SQL INSERT, Markdown, HTML et XML.

## Copie de lignes

{=secondary-c} copie les cellules sélectionnées dans un format que vous pouvez coller dans un tableur. Pour les autres formats, faites un clic droit
et choisissez **Copier les lignes en**. **Copier pour IN** copie les valeurs sous forme de liste pour une condition `IN` :

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Import d’un fichier
where: Clic droit sur une table > Importer un fichier

Vous pouvez importer des fichiers CSV et des feuilles Excel ou LibreOffice. ripgrip associe les colonnes d’après leur nom, et vous associez les autres
vous-même. Si une ligne contient une erreur, ripgrip vous l’indique et n’importe aucune ligne.

![Un fichier CSV, avec une colonne de la table pour chaque champ](import)

Pour créer une table à partir d’un fichier, faites un clic droit sur un schéma et choisissez **Importer un fichier dans une nouvelle table…**. ripgrip
déduit du fichier les noms et les types des colonnes.

## Formats CSV
menu: Fichier > Formats CSV

Vous pouvez créer des formats avec un autre délimiteur, d’autres guillemets ou un autre encodage. L’exemple montre le résultat des réglages actuels.

![Un format avec des points-virgules](csv-formats)

## Copie d’une table vers une autre base de données
where: Clic droit sur une table > Copier la table vers

Les bases de données peuvent être de types différents, par exemple PostgreSQL et SQLite. Vous pouvez aussi faire glisser la table sur l’autre source
de données.

ripgrip copie les colonnes, la clé primaire et les index. Il ne copie pas les clés étrangères, les contraintes CHECK ni les triggers.

Pour copier le résultat d’une requête, ouvrez son menu d’export et choisissez **Table d’une source de données…**.

## Dumps
where: Clic droit sur un schéma ou une table > Dump vers un fichier SQL

Un dump enregistre la structure, les lignes ou les deux dans un fichier `.sql`. Si vous avez installé `pg_dump` ou `mysqldump`, vous pouvez l’utiliser
pour créer le dump. Choisissez **Restaurer une sauvegarde…** pour restaurer un dump et **Exécuter un fichier SQL…** pour exécuter un autre script.

## Export avec les lignes liées
where: Clic droit sur une ligne > Exporter avec les lignes liées

ripgrip exporte les lignes sélectionnées avec les lignes liées par des clés étrangères. Pour une commande client, il s’agit du client, des articles de
la commande et des produits. Vous pouvez ainsi copier une petite partie d’une base de production dans une base de test.

![Une commande, avec des lignes de trois autres tables](related)

Vous ne pouvez pas exclure les tables dont la coche est pâle, car d’autres lignes y font référence. Les autres tables sont au choix. Dans les colonnes
que vous cochez sous **Anonymiser les valeurs**, ripgrip remplace les valeurs par des noms, des adresses e-mail ou d’autres données fictives.

: Cet export fonctionne avec PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server et SQLite. ripgrip ne suit que les clés étrangères.
