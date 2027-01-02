# Éditeur SQL

## Complétion
key: editor.complete

Des suggestions s’affichent au cours de la saisie. Sélectionnez un élément avec les touches fléchées ou avec {=ctrl-n} et {=ctrl-p}, puis appuyez sur {=enter} ou {=tab} pour l’insérer.

![Des jointures suggérées après JOIN](completion)

Outre les noms de tables, les noms de colonnes et les mots-clés, la complétion propose les éléments suivants :

- Des jointures complètes, d’après les clés étrangères
- Après un alias et un point : toutes les colonnes
- Après `INSERT INTO customers` : toutes les valeurs d’une ligne
- Après `SELECT` ou `GROUP BY` : toutes les colonnes à la fois
- Après `USE` : les noms des bases de données
- Après `::` et pour les nouvelles colonnes : les types de données

Vous pouvez adapter la complétion dans **Réglages** > **Éditeur SQL**, par exemple pour ajouter un alias aux noms de tables ou pour ne proposer que les noms du schéma actuel.

Le SQL contenu dans une chaîne est également coloré et complété, par exemple après `EXECUTE` ou `PREPARE … FROM`. Pour les autres chaînes, saisissez `/* language=SQL */` juste avant.

## Modèles
menu: Code > Modèles d’instructions

Les modèles vous permettent d’insérer du SQL que vous utilisez souvent en saisissant un nom court. Par exemple, saisissez `sel` et sélectionnez ce modèle dans la liste pour insérer `SELECT * FROM`. Si le modèle contient des emplacements à remplir, appuyez sur {=tab} pour passer au suivant.

![La liste des modèles](templates)

Vous pouvez aussi créer vos propres modèles.

1. Sélectionnez le SQL à utiliser comme modèle.
2. Sélectionnez **Enregistrer comme modèle…** dans le menu **Code**.
3. Écrivez les emplacements au format `${name}`. `${selected}` est remplacé par le texte sélectionné au moment où vous utilisez le modèle.

Certains modèles se saisissent après le nom d’une table ou d’une colonne suivi d’un point. Par exemple, `orders.from` est remplacé par `SELECT * FROM orders`, et `total.between` par une condition sur la colonne `total`.

| Après | Modèles |
| --- | --- |
| une table | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| une colonne | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## Vérifications et corrections
key: editor.changes editor.next-problem

Les problèmes détectés dans votre SQL sont soulignés, par exemple les noms inexistants, `= NULL` et `DELETE` sans `WHERE`.

- Pour afficher les corrections disponibles, appuyez sur {editor.changes}.
- Pour passer au problème suivant, appuyez sur {editor.next-problem}.

![Un nom erroné et la correction proposée](editor-fixes)

Vous pouvez aussi appuyer sur {editor.changes} pour transformer du SQL qui ne contient aucun problème, par exemple :

- Remplacer `*` par les noms de toutes les colonnes
- Déplacer une sous-requête dans `WITH`
- Regrouper plusieurs conditions `OR` avec `IN`

Vous pouvez désactiver chaque vérification séparément dans **Réglages** > **Vérifications SQL**. Le panneau **Problèmes** répertorie les problèmes de l’onglet ouvert.

## Informations et navigation
key: editor.describe editor.definition

Placez le pointeur sur un nom pour afficher les colonnes d’une table, le type d’une colonne ou les arguments d’une fonction. Vous pouvez utiliser les raccourcis suivants pour le nom sous le curseur :

- {editor.describe} : afficher les informations
- {editor.arguments} : afficher les arguments d’une fonction
- {editor.definition} : aller à la définition
- {editor.data} : ouvrir les données de la table
- {editor.next-usage} : aller à l’occurrence suivante du nom
- {editor.usages} : rechercher le nom dans toutes les consoles et tous les fichiers
- {editor.rename} : renommer

Lorsque vous renommez un alias, une colonne ou une table, toutes ses occurrences dans l’instruction sont modifiées. Les noms dans la base de données restent inchangés.

## Formater le SQL
menu: Code > Formater le SQL
key: editor.format

Vous pouvez appliquer des sauts de ligne et des retraits uniformes à votre SQL. Si des instructions sont sélectionnées, seule la sélection est formatée. Sinon, tout le texte est formaté.

```sql
select id,total from orders where status='paid' and total>100
```

Le SQL ci-dessus devient :

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![La page Format SQL des réglages](settings-format)

Vous pouvez modifier le format dans **Réglages** > **Format SQL**.

## Raccourcis d’édition

| | |
| --- | --- |
| {editor.duplicate} | Dupliquer la ligne ou la sélection |
| {editor.delete-line} | Supprimer la ligne |
| {editor.move-line-up} {editor.move-line-down} | Déplacer la ligne vers le haut ou vers le bas |
| {editor.comment} | Commenter ou décommenter les lignes |
| {editor.next-occurrence} | Ajouter l’occurrence suivante du mot à la sélection |
| {editor.columns} | Sélectionner en colonne |
| {editor.extend} {editor.shrink} | Étendre ou réduire la sélection |
| {editor.surround} | Entourer la sélection, par exemple avec `coalesce( )` ou `CASE` |
| {paste-earlier} | Coller un texte copié précédemment |

## Macros
menu: Modifier > Macros

Vous pouvez enregistrer les touches saisies dans l’éditeur et les rejouer.

1. Sélectionnez **Macros** > **Démarrer ou arrêter l'enregistrement d'une macro**.
2. Modifiez le texte au clavier.
3. Cliquez sur **Enregistrement d'une macro** dans la barre d’état et saisissez un nom pour enregistrer la macro.

Pour répéter le dernier enregistrement, sélectionnez **Exécuter la dernière macro**. Pour exécuter une macro enregistrée, sélectionnez **Exécuter une macro…**.

## Mode Vim

Pour utiliser les touches de Vim dans l’éditeur, cochez **Mode Vim** dans **Réglages** > **Éditeur SQL**. Le mode actuel est affiché dans la barre d’état.

| | |
| --- | --- |
| `is` `as` | L’instruction SQL à la position du curseur, par exemple `dis` ou `yas` |
| `gc` | Commenter ou décommenter ; `gcc` pour une ligne |
| `gd` | Aller à la définition |
| `/` `?` | Rechercher vers le bas ou vers le haut |
| `:s` `:%s` | Remplacer dans la ligne ou dans tout le texte |
| `:w` `:q` `:wq` | Enregistrer, fermer, ou enregistrer et fermer l’onglet |

Sous Windows et Linux, `Ctrl+B`, `Ctrl+D`, `Ctrl+F`, `Ctrl+R`, `Ctrl+U` et `Ctrl+V` sont des touches de Vim dans les modes normal et visuel.

## Scripts longs

Dans un script qui contient de nombreuses instructions, appuyez sur {editor.statements} pour ouvrir la liste des instructions. Pour passer à l’instruction suivante, appuyez sur {editor.next-statement}.

Pour replier une instruction, cliquez sur la flèche à côté de la ligne. Les lignes comprises entre `-- region` et `-- endregion` peuvent être repliées ensemble.
