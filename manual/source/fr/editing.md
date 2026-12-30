# Modifier des données

Vous pouvez modifier les données directement dans les tables et les résultats de requêtes. Vos modifications ne sont enregistrées dans la base de données que lorsque vous les envoyez.

![Une ligne modifiée, une ligne supprimée et une nouvelle ligne](edit-pending)

Les cellules modifiées s’affichent en bleu, les lignes supprimées en gris et les nouvelles lignes en vert.

## Modifier des cellules

Double-cliquez sur une cellule, ou sélectionnez-la et appuyez sur {=enter}. Saisissez une valeur et appuyez sur {=tab} pour passer à la cellule suivante. Si vous sélectionnez plusieurs cellules et saisissez une valeur, elle est appliquée à toutes les cellules sélectionnées.

Vous pouvez aussi sélectionner des cellules ou des lignes et utiliser les raccourcis suivants :

| | |
| --- | --- |
| {data.null} | Définir la valeur NULL |
| {data.default} | Définir la valeur par défaut de la colonne |
| {data.choose} | Sélectionner dans une liste (clés étrangères, énumérations, booléens) |
| {data.sql} | Saisir une expression SQL telle que `now()` |
| {data.clone} | Cloner la ligne |
| {data.delete} | Supprimer les lignes sélectionnées |
| {=secondary-z} | Annuler la dernière modification |

Faites un clic droit sur une cellule pour générer un UUID, enregistrer la valeur dans un fichier ou charger une valeur depuis un fichier.

## Coller depuis un tableur

Vous pouvez coller des cellules copiées dans Excel ou dans un programme similaire. Sélectionnez la première cellule de la plage de destination et appuyez sur {=secondary-v}. S’il n’y a pas assez de lignes, de nouvelles lignes sont ajoutées.

## Envoyer les modifications
key: run

1. Cliquez sur **Aperçu des modifications en attente** et vérifiez le SQL.
2. Cliquez sur la flèche verte ou appuyez sur {run}.

Toutes les modifications sont enregistrées dans une seule transaction.

![Les instructions qui correspondent aux modifications ci-dessus](edit-preview)

Si un autre utilisateur a modifié la même cellule depuis le chargement des données, ripgrip vous demande quelle valeur enregistrer.

![Une cellule avec deux nouvelles valeurs](edit-newer)

Pour abandonner toutes les modifications que vous n’avez pas envoyées, cliquez sur **Annuler les modifications**.

## Limites

Vous ne pouvez pas modifier les données suivantes :

- Les vues
- Les résultats qui proviennent de plusieurs tables
- Les résultats qui ne contiennent pas la clé primaire de la table
- Les colonnes calculées

Dans une table sans clé primaire, vous ne pouvez pas modifier les lignes dont toutes les valeurs sont identiques à celles d’une autre ligne.
