# Modification des données

Les modifications sont enregistrées dans la base de données lorsque vous les envoyez.

![Une ligne modifiée, une ligne supprimée et une nouvelle ligne](edit-pending)

Les cellules modifiées sont affichées en bleu, les lignes supprimées en gris et les nouvelles lignes en vert.

## Modification des cellules

Double-cliquez sur une cellule, ou sélectionnez-la et appuyez sur {=enter}. Appuyez sur {=tab} pour passer à la cellule suivante. Si vous sélectionnez
plusieurs cellules et saisissez une valeur, celle-ci est appliquée à toutes les cellules sélectionnées.

| | |
| --- | --- |
| {data.null} | Mettre à NULL |
| {data.default} | Mettre à la valeur par défaut de la colonne |
| {data.choose} | Choisir dans une liste, pour les clés étrangères, les énumérations et les booléens |
| {data.sql} | Saisir une expression SQL telle que `now()` |
| {data.clone} | Cloner la ligne |
| {data.delete} | Supprimer les lignes sélectionnées |
| {=secondary-z} | Annuler la dernière modification |

Le menu contextuel permet de générer un UUID, d’enregistrer une cellule dans un fichier ou de la charger depuis un fichier.

## Collage depuis un tableur

Copiez des cellules dans Excel ou dans un autre programme et appuyez sur {=secondary-v}. Les valeurs sont collées à partir de la cellule sélectionnée.
S’il n’y a pas assez de lignes, de nouvelles lignes sont ajoutées.

## Envoi des modifications
key: run

Cliquez sur **Aperçu des modifications en attente** pour vérifier le SQL. Cliquez sur la flèche verte ou appuyez sur {run} pour envoyer les
modifications. Elles sont toutes envoyées dans une seule transaction.

![Les instructions qui correspondent aux modifications ci-dessus](edit-preview)

Si quelqu’un d’autre a modifié la même cellule depuis que vous l’avez chargée, ripgrip demande quelle valeur conserver.

![Une cellule avec deux nouvelles valeurs](edit-newer)

**Annuler les modifications** abandonne toutes les modifications que vous n’avez pas envoyées.

## Limites

Vous ne pouvez pas modifier :

- les vues, ainsi que les résultats issus de plusieurs tables
- les résultats sans la clé primaire de la table
- les colonnes calculées

Une table sans clé primaire peut être modifiée si ripgrip est en mesure de distinguer ses lignes.
