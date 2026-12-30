# Modification des données

ripgrip enregistre vos modifications dans la base de données lorsque vous les envoyez.

![Une ligne modifiée, une ligne supprimée et une nouvelle ligne](edit-pending)

Les cellules modifiées sont bleues, les lignes supprimées grises et les nouvelles lignes vertes.

## Modification des cellules

Double-cliquez sur une cellule, ou sélectionnez-la et appuyez sur {=enter}. Appuyez sur {=tab} pour passer à la cellule suivante. Si vous sélectionnez
plusieurs cellules et saisissez une valeur, ripgrip l’inscrit dans toutes ces cellules.

| | |
| --- | --- |
| {data.null} | Mettre à NULL |
| {data.default} | Mettre à la valeur par défaut de la colonne |
| {data.choose} | Choisir dans une liste, pour les clés étrangères, les énumérations et les booléens |
| {data.sql} | Saisir une expression SQL telle que `now()` |
| {data.clone} | Cloner la ligne |
| {data.delete} | Supprimer les lignes sélectionnées |
| {=secondary-z} | Annuler la dernière modification |

Avec le menu contextuel, vous pouvez générer un UUID, enregistrer une cellule dans un fichier ou la charger depuis un fichier.

## Collage depuis un tableur

Copiez des cellules dans Excel ou dans un autre programme et appuyez sur {=secondary-v}. ripgrip remplit la table à partir de la cellule sélectionnée
et ajoute des lignes s’il en manque.

## Envoi des modifications
key: run

Cliquez sur **Aperçu des modifications en attente** pour vérifier le SQL. Pour envoyer les modifications, cliquez sur la flèche verte ou appuyez sur
{run}. ripgrip les envoie toutes dans une seule transaction.

![Les instructions qui correspondent aux modifications ci-dessus](edit-preview)

Si quelqu’un d’autre a modifié la même cellule depuis que vous l’avez chargée, ripgrip demande quelle valeur conserver.

![Une cellule avec deux nouvelles valeurs](edit-newer)

**Annuler les modifications** abandonne toutes les modifications que vous n’avez pas envoyées.

## Limites

Vous ne pouvez pas modifier :

- les vues, ainsi que les résultats issus de plusieurs tables
- les résultats sans la clé primaire de la table
- les colonnes calculées

Vous pouvez modifier une table sans clé primaire si ripgrip peut distinguer ses lignes.
