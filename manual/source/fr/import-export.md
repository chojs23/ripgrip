# Import et export

## Export de lignes
where: Bouton avec une flèche, au-dessus d’une table ou d’un résultat

Choisissez un format et un fichier. Toutes les lignes de la requête sont exportées, et pas seulement les lignes chargées. Les formats disponibles sont
CSV, TSV, Excel, JSON, SQL INSERT, Markdown, HTML et XML.

## Copie de lignes

{=secondary-c} copie les cellules sélectionnées dans un format qui peut être collé dans un tableur. Pour les autres formats, faites un clic droit et
choisissez **Copier les lignes en**. **Copier pour IN** copie les valeurs sous forme de liste pour une condition `IN` :

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Import d’un fichier
where: Clic droit sur une table > Importer un fichier

Vous pouvez importer des fichiers CSV et des feuilles Excel ou LibreOffice. Les colonnes sont associées d’après leur nom, et vous pouvez associer les
autres vous-même. En cas d’erreur, aucune ligne n’est importée et ripgrip indique la ligne qui contient l’erreur.

![Un fichier CSV, avec une colonne de la table pour chaque champ](import)

Pour créer une table à partir d’un fichier, faites un clic droit sur un schéma et choisissez **Importer un fichier dans une nouvelle table…**. Les
noms et les types des colonnes sont déterminés d’après le fichier.

## Formats CSV
menu: Fichier > Formats CSV

Vous pouvez créer des formats avec un autre délimiteur, d’autres guillemets ou un autre encodage. L’exemple montre le résultat des réglages actuels.

![Un format avec des points-virgules](csv-formats)

## Copie d’une table vers une autre base de données
where: Clic droit sur une table > Copier la table vers

Les bases de données peuvent être de types différents, par exemple PostgreSQL et SQLite. Vous pouvez aussi faire glisser la table sur l’autre source
de données.

Les colonnes, la clé primaire et les index sont copiés. Les clés étrangères, les contraintes CHECK et les triggers ne sont pas copiés.

Pour copier le résultat d’une requête, ouvrez son menu d’export et choisissez **Table d’une source de données…**.

## Dumps
where: Clic droit sur un schéma ou une table > Dump vers un fichier SQL

Un dump enregistre la structure, les lignes ou les deux dans un fichier `.sql`. Si `pg_dump` ou `mysqldump` est installé, vous pouvez l’utiliser pour
créer le dump. Pour restaurer un dump, choisissez **Restaurer une sauvegarde…**. Pour exécuter d’autres scripts, choisissez **Exécuter un fichier
SQL…**.

## Export avec les lignes liées
where: Clic droit sur une ligne > Exporter avec les lignes liées

Cette fonction exporte les lignes sélectionnées avec les lignes qui leur sont liées par des clés étrangères. Pour une commande client, il s’agit du
client, des articles de la commande et des produits. Vous pouvez ainsi copier une petite partie d’une base de production dans une base de test.

![Une commande, avec des lignes de trois autres tables](related)

Les tables dont la coche est pâle sont obligatoires, car d’autres lignes y font référence. Vous pouvez choisir les autres tables. Si vous choisissez
des colonnes dans **Anonymiser les valeurs**, leurs valeurs sont remplacées par des noms, des adresses e-mail ou d’autres données fictives.

: Cette fonction est disponible pour PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server et SQLite. Seules les clés étrangères sont prises en compte.
