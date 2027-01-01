# Import et export

## Exporter des lignes
where: Bouton avec une flèche, en dessous d’une table ou d’un résultat

Vous pouvez enregistrer une table ou un résultat de requête dans un fichier. Sélectionnez un format et un fichier pour exporter toutes les lignes, y compris celles qui n’ont pas encore été chargées.

Les formats pris en charge sont CSV, TSV, Excel, JSON, SQL INSERT, SQL UPDATE, Markdown, HTML et XML. SQL UPDATE est disponible pour les lignes d’une seule table qui contiennent la clé primaire.

Pour exporter plusieurs tables, sélectionnez-les dans l’explorateur, faites un clic droit dessus et sélectionnez **Exporter les données…**. Chaque table est enregistrée dans un fichier distinct du dossier que vous sélectionnez.

Dans **Options**, en bas du menu d’exportation, vous pouvez ajouter les noms des colonnes, les numéros de ligne ou une instruction `CREATE TABLE` (**Définition de la table**), intervertir les lignes et les colonnes, ou ignorer les colonnes calculées. Les mêmes options s’appliquent aux lignes copiées.

## Copier des lignes

Sélectionnez des cellules et appuyez sur {=secondary-c} pour les copier dans un format que vous pouvez coller dans un tableur. Pour les copier dans un autre format, faites un clic droit et sélectionnez **Copier les lignes en**.

Si vous sélectionnez **Copier pour IN**, les valeurs sont copiées sous forme de liste que vous pouvez utiliser dans une condition `IN`.

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Importer un fichier
where: Clic droit sur une table > Importer un fichier

Vous pouvez ajouter à une table les données d’un fichier CSV ou d’une feuille Excel ou LibreOffice. Les colonnes de même nom sont associées automatiquement. Vous pouvez associer les autres colonnes manuellement.

![Un fichier CSV, avec une colonne de la table pour chaque champ](import)

Si le fichier contient une erreur, le numéro de la ligne s’affiche et aucune ligne n’est ajoutée.

Pour créer une table à partir d’un fichier, faites un clic droit sur un schéma et sélectionnez **Importer un fichier dans une nouvelle table…**. Les noms et les types des colonnes sont déterminés d’après le contenu du fichier.

## Formats CSV
menu: Fichier > Formats CSV

Vous pouvez ajouter des formats CSV avec un délimiteur, des guillemets et un encodage spécifiques.

![Un format avec des points-virgules](csv-formats)

## Copier une table vers une autre base de données
where: Clic droit sur une table > Copier la table vers

Vous pouvez copier une table vers une autre base de données. Les deux bases peuvent être de types différents, par exemple PostgreSQL et SQLite. Vous pouvez aussi faire glisser la table sur une autre source de données dans l’explorateur. Si vous sélectionnez plusieurs tables, elles sont copiées ensemble.

Les colonnes, la clé primaire et les index sont copiés avec les données. Les clés étrangères, les contraintes CHECK et les triggers ne sont pas copiés.

Pour copier un résultat de requête vers une autre base de données, sélectionnez **Table d’une source de données…** dans le menu d’export du résultat.

## Dumps
where: Clic droit sur un schéma ou une table > Dump vers un fichier SQL

Vous pouvez enregistrer la structure et les données d’une base de données dans un fichier `.sql`. Il est également possible d’enregistrer uniquement la structure, uniquement les données ou uniquement les tables que vous sélectionnez. Si `pg_dump` ou `mysqldump` est installé, vous pouvez l’utiliser pour créer le dump.

Pour restaurer un dump, sélectionnez **Restaurer une sauvegarde…**. Pour exécuter d’autres scripts SQL, sélectionnez **Exécuter un fichier SQL…**. Si vous sélectionnez plusieurs fichiers, ils sont exécutés dans l’ordre de leurs noms.

Pour exécuter des fichiers SQL dans plusieurs bases de données, sélectionnez **Exécuter** > **Exécuter des fichiers SQL…**, puis ajoutez les fichiers et les bases de données. Les bases de données sont traitées l’une après l’autre. Pour réutiliser les mêmes fichiers et bases de données, saisissez un nom et cliquez sur **Enregistrer la configuration**.

## Exporter avec les lignes liées
where: Clic droit sur une ligne > Exporter avec les lignes liées

Lorsque vous exportez des lignes sélectionnées, vous pouvez inclure les lignes d’autres tables qui leur sont liées par des clés étrangères. Par exemple, si vous sélectionnez une commande, le client, les articles de la commande et les produits correspondants sont également exportés.

![Une commande, avec des lignes de trois autres tables](related)

Sélectionnez les tables à inclure dans la liste. Les tables dont la coche est pâle ne peuvent pas être exclues, car d’autres lignes y font référence.

Si vous ne souhaitez pas exporter des valeurs telles que des noms ou des adresses e-mail, sélectionnez les colonnes concernées sous **Anonymiser les valeurs**. Des valeurs fictives sont alors enregistrées à la place des valeurs réelles.

: Cette fonction est disponible pour PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, Oracle, SQLite et DuckDB. Seules les lignes liées par des clés étrangères sont incluses.
