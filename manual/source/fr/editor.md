# Éditeur SQL
Complétion, vérifications et raccourcis pour écrire du SQL. Tous tiennent compte de vos tables et du dialecte du serveur.

## Complétion
key: editor.complete

Les suggestions apparaissent pendant la saisie. {=enter} ou {=tab} en accepte une. Les flèches, ou {=ctrl-n} et {=ctrl-p}, passent de l’une à
l’autre.

![Des jointures suggérées après JOIN](completion)

En plus des noms et des mots-clés, l’éditeur propose :

- des jointures entières, d’après les clés étrangères
- toutes les colonnes après un alias et un point
- une ligne complète après `INSERT INTO customers`
- les bases de données après `USE`

## Modèles
menu: Code > Modèles d’instructions

Tapez `sel` et acceptez la suggestion pour obtenir `SELECT * FROM`. {=tab} passe à l’emplacement suivant.

![La liste des modèles](templates)

Pour créer le vôtre, sélectionnez du SQL et choisissez **Enregistrer comme modèle…** dans le menu **Code**. Un emplacement s’écrit `${name}`, et
`${selected}` reçoit le texte sélectionné.

Certains modèles s’écrivent derrière un nom. `orders.from` devient `SELECT * FROM orders`, et `total.between` devient une condition.

| Derrière | Modèles |
| --- | --- |
| une table | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| une colonne | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## Vérifications et corrections
key: editor.changes editor.next-problem

Une ligne ondulée signale un problème : un nom qui n’existe pas, `= NULL`, un `DELETE` sans `WHERE` et 35 autres. {editor.changes} montre
les corrections possibles. {editor.next-problem} passe au problème suivant.

![Un nom erroné, et la correction proposée](editor-fixes)

{editor.changes} sert aussi quand tout est correct : remplacer `*` par toutes les colonnes, déplacer une sous-requête dans `WITH`, ou
transformer une suite de `OR` en `IN`.

Chaque vérification se désactive dans **Réglages** > **Vérifications SQL**. Le panneau **Problèmes** liste tous ceux de l’onglet ouvert.

## Consulter et atteindre
key: editor.describe editor.definition

Survolez un nom, ou appuyez sur {editor.describe}, pour savoir ce que c’est : les colonnes d’une table, le type d’une colonne, les arguments d’une
fonction. {editor.definition} va à son origine. {editor.data} ouvre les données de la table.

{editor.next-usage} va à l’endroit suivant où figure le même nom. {editor.rename} renomme un alias, une colonne ou une table dans toute
l’instruction. La base de données elle-même ne change pas.

## Formater
menu: Code > Formater le SQL
key: editor.format

```sql
select id,total from orders where status='paid' and total>100
```

devient

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![La page Format SQL des réglages](settings-format)

Les réglages comptent 19 options, avec un exemple qui change au fil des essais.

## Modifier plus vite

| | |
| --- | --- |
| {editor.duplicate} | Dupliquer la ligne ou la sélection |
| {editor.delete-line} | Supprimer la ligne |
| {editor.move-line-up} {editor.move-line-down} | Déplacer la ligne |
| {editor.comment} | Mettre les lignes en commentaire, ou l’inverse |
| {editor.next-occurrence} | Sélectionner le mot identique suivant, pour avoir plusieurs curseurs |
| {editor.columns} | Sélectionner un bloc de colonnes |
| {editor.extend} {editor.shrink} | Étendre ou réduire la sélection : mot, condition, clause, instruction |
| {editor.surround} | Entourer la sélection, par exemple de `coalesce( )` ou de `CASE` |
| {paste-earlier} | Coller un texte copié plus tôt |

## Longs scripts

{editor.statements} liste toutes les instructions du script. {editor.next-statement} va à la suivante. La flèche à côté d’une ligne la replie. Les
lignes entre `-- region` et `-- endregion` se replient ensemble.
