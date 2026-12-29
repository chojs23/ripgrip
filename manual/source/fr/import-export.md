# Import et export
D’une base de données à un fichier et inversement, ou directement d’une base à une autre.

## Exporter des lignes
where: Bouton avec une flèche, au-dessus d’une table ou d’un résultat

Choisissez un format et un fichier. ripgrip écrit toutes les lignes de la requête, pas seulement celles qui sont chargées. Les formats sont CSV, TSV,
Excel, JSON, INSERT en SQL, Markdown, HTML et XML.

## Copier des lignes

{=secondary-c} copie les cellules sélectionnées pour un tableur. **Copier les lignes en**, dans le menu contextuel, propose les autres formats, et
**Copier pour IN** en fait une liste pour une condition :

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Importer un fichier
where: Clic droit sur une table > Importer un fichier

ripgrip lit les fichiers CSV et les feuilles d’Excel et de LibreOffice. Il associe les colonnes par leur nom, et vous corrigez ce qu’il n’a pas trouvé.
Toutes les lignes sont importées, ou aucune, et une erreur indique la ligne.

![Un fichier CSV, avec un champ pour chaque colonne de la table](import)

Pour créer une table à partir d’un fichier, faites un clic droit sur un schéma et choisissez **Importer un fichier dans une nouvelle table…**. Les noms
et les types viennent du fichier.

## Vos propres formats CSV
menu: Fichier > Formats CSV

Pour les fichiers avec un autre délimiteur, d’autres guillemets ou un autre encodage. L’exemple en bas montre l’aspect du fichier.

![Un format avec des points-virgules](csv-formats)

## Copier une table dans une autre base
where: Clic droit sur une table > Copier la table vers

Fonctionne aussi entre des bases de types différents, par exemple de PostgreSQL à SQLite. Vous pouvez également glisser la table sur l’autre source de
données.

Les colonnes, la clé primaire et les index sont copiés. Les clés étrangères, les contraintes CHECK et les triggers ne le sont pas.

Un résultat se copie de la même façon : **Table d’une source de données…** dans son menu d’export.

## Dumps
where: Clic droit sur un schéma ou une table > Dump vers un fichier SQL

Écrit un fichier `.sql` avec la structure, les lignes ou les deux. Si `pg_dump` ou `mysqldump` est installé, ripgrip peut aussi s’en servir.
**Restaurer une sauvegarde…** relit ces fichiers, et **Exécuter un fichier SQL…** exécute tout autre script.

## Exporter avec les lignes liées
where: Clic droit sur une ligne > Exporter avec les lignes liées

Prend quelques lignes et tout ce qui s’y rattache, par exemple une commande avec son client, ses articles et leurs produits. C’est pratique pour
reproduire sur votre ordinateur un bug de la production.

![Une commande, avec des lignes de trois autres tables](related)

Les tables à la coche pâle sont nécessaires, car d’autres lignes y font référence. Le reste est à votre choix. Sous **Anonymiser les valeurs**, vous
choisissez les colonnes à remplir de valeurs inventées, comme les noms et les e-mails.

: Pour PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server et SQLite. ripgrip ne suit que les clés étrangères.
