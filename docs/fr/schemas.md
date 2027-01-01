# Tables et schémas

## Modifier une table
where: Clic droit sur une table > Modifier la table
key: explorer.modify

Vous pouvez modifier la structure d’une table sans écrire de SQL. Effectuez vos modifications dans les onglets des colonnes, des index, des clés étrangères et des contraintes CHECK. Le SQL qui sera exécuté s’affiche en bas, où vous pouvez aussi le modifier.

![Une nouvelle colonne et l’instruction qui l’ajoute](modify-table)

Pour créer une table, faites un clic droit sur un schéma et sélectionnez **Nouvelle table…**.

SQLite et DuckDB ne permettent pas de modifier directement certains éléments d’une table existante. Dans ce cas, ripgrip crée une nouvelle table avec les modifications, y copie les données et remplace l’ancienne table.

## Renommer, vider et supprimer des objets
key: explorer.rename explorer.drop

Lorsque vous renommez, videz ou supprimez un objet, une boîte de dialogue de confirmation affiche d’abord le SQL.

Vous pouvez aussi sélectionner plusieurs objets pour les supprimer ensemble, ou plusieurs tables pour les vider. Les clés étrangères déterminent l’ordre.

## Vues, routines et déclencheurs

Les vues, les routines, les déclencheurs et d’autres objets s’écrivent en SQL.

- Pour créer un objet, faites un clic droit sur un schéma et sélectionnez le type d’objet dans **Nouveau dans la console**. Pour créer un déclencheur, faites un clic droit sur la table et sélectionnez **Nouveau déclencheur dans la console**.
- Pour modifier un objet, sélectionnez-le et appuyez sur {explorer.ddl} pour ouvrir son DDL. Modifiez le SQL, puis cliquez sur **Envoyer**.
- Pour modifier les commentaires d’une vue et de ses colonnes, ou d’une routine, faites un clic droit dessus et sélectionnez **Modifier…**. Cette fonction est disponible pour PostgreSQL, SQL Server et les routines de MySQL et MariaDB.
- Pour appeler une routine, faites un clic droit dessus et sélectionnez **Appeler dans la console**. Vous saisissez les arguments au moment de l’exécution.

: Les définitions des objets Redshift ne peuvent pas être modifiées.

## Modifier de grandes tables

Lorsque vous modifiez la structure d’une grande table, il est possible que les autres utilisateurs ne puissent pas l’utiliser avant la fin de l’opération. Un [avertissement](safe-changes#risky) s’affiche avant l’exécution d’une telle modification.
