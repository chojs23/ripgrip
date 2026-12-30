# Tables et schémas

## Modifier une table
where: Clic droit sur une table > Modifier la table
key: explorer.modify

Vous pouvez modifier la structure d’une table sans écrire de SQL. Effectuez vos modifications dans les onglets des colonnes, des index et des clés étrangères. Le SQL qui sera exécuté s’affiche en bas.

![Une nouvelle colonne et l’instruction qui l’ajoute](modify-table)

Pour créer une table, faites un clic droit sur un schéma et sélectionnez **Nouvelle table…**. La boîte de dialogue qui s’ouvre est la même que pour modifier une table.

SQLite ne permet pas de modifier directement certains éléments d’une table existante. Dans ce cas, ripgrip crée une nouvelle table avec les modifications, y copie les données et remplace l’ancienne table.

## Renommer, vider et supprimer des objets
key: explorer.rename explorer.drop

Lorsque vous renommez, videz ou supprimez un objet, une boîte de dialogue de confirmation affiche d’abord le SQL.

Vous pouvez aussi sélectionner plusieurs objets pour les supprimer ensemble. Ils sont supprimés dans l’ordre imposé par les clés étrangères.

## Vues et routines

Les vues et les routines s’écrivent en SQL dans une console. Faites un clic droit dessus dans l’explorateur pour utiliser les commandes suivantes :

- **Nouvelle vue dans la console** insère dans une console une instruction qui crée une vue.
- **Appeler dans la console** insère dans une console une instruction qui appelle la routine. Vous saisissez les arguments au moment de l’exécution.

Pour modifier une vue ou une routine existante, appuyez sur {explorer.ddl} pour ouvrir son DDL, puis sélectionnez **DDL vers la console**. Modifiez le SQL dans la console et exécutez-le.

## Modifier de grandes tables

Lorsque vous modifiez la structure d’une grande table, il est possible que les autres utilisateurs ne puissent pas l’utiliser avant la fin de l’opération. Un [avertissement](safe-changes#risky) s’affiche avant l’exécution d’une telle modification.
