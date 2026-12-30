# Éditeur SQL

## Complétion
key: editor.complete

La liste de suggestions s’ouvre pendant la saisie. Sélectionnez une suggestion avec les touches fléchées ou avec {=ctrl-n} et {=ctrl-p}, puis appuyez
sur {=enter} ou {=tab} pour l’insérer.

![Des jointures suggérées après JOIN](completion)

Outre les noms et les mots-clés, la liste contient :

- des jointures complètes, d’après les clés étrangères
- toutes les colonnes, après un alias et un point
- une ligne complète, après `INSERT INTO customers`
- les noms des bases de données, après `USE`

## Modèles
menu: Code > Modèles d’instructions

Un modèle insère un fragment de SQL lorsque vous saisissez son nom. Par exemple, `sel` insère `SELECT * FROM`. Appuyez sur {=tab} pour passer à
l’emplacement suivant.

![La liste des modèles](templates)

Pour créer un modèle, sélectionnez le SQL et choisissez **Enregistrer comme modèle…** dans le menu **Code**. Les emplacements s’écrivent `${name}`.
`${selected}` représente le texte sélectionné.

Certains modèles se saisissent après un nom. `orders.from` devient `SELECT * FROM orders`, et `total.between` devient une condition sur `total`.

| Après | Modèles |
| --- | --- |
| une table | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| une colonne | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## Vérifications et corrections
key: editor.changes editor.next-problem

ripgrip souligne les problèmes tels que les noms inconnus, `= NULL` et `DELETE` sans `WHERE`. Il effectue 38 vérifications. Appuyez sur
{editor.changes} pour afficher les corrections, ou sur {editor.next-problem} pour passer au problème suivant.

![Un nom erroné et la correction proposée](editor-fixes)

{editor.changes} permet aussi de remplacer `*` par toutes les colonnes, de déplacer une sous-requête dans `WITH` et de regrouper plusieurs conditions
`OR` avec `IN`.

Vous pouvez désactiver chaque vérification séparément dans **Réglages** > **Vérifications SQL**. Le panneau **Problèmes** répertorie les problèmes de
l’onglet ouvert.

## Informations et navigation
key: editor.describe editor.definition

Survolez un nom ou appuyez sur {editor.describe} pour afficher les colonnes d’une table, le type d’une colonne ou les arguments d’une fonction.
{editor.definition} mène à la définition, et {editor.data} ouvre les données de la table.

{editor.next-usage} passe à l’occurrence suivante du nom. {editor.rename} renomme un alias, une colonne ou une table dans l’instruction. La base de
données n’est pas modifiée.

## Formatage du SQL
menu: Code > Formater le SQL
key: editor.format

Cette commande formate les instructions sélectionnées, ou tout le texte si rien n’est sélectionné.

```sql
select id,total from orders where status='paid' and total>100
```

Résultat :

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![La page Format SQL des réglages](settings-format)

Vous pouvez modifier le format dans **Réglages** > **Format SQL**. La page contient 19 options et un exemple qui montre leur effet.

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
| {paste-earlier} | Coller depuis l’historique du presse-papiers |

## Scripts longs

{editor.statements} affiche la liste des instructions du script, et {editor.next-statement} passe à l’instruction suivante. Pour replier une
instruction, cliquez sur la flèche à côté de la ligne. Les lignes comprises entre `-- region` et `-- endregion` peuvent être repliées ensemble.
