# Modifier les données
Les modifications restent dans la fenêtre jusqu’à l’envoi. Elles sont alors toutes écrites, ou aucune.

![Une ligne modifiée, une supprimée et une nouvelle](edit-pending)

Les cellules bleues sont modifiées, les lignes grises seront supprimées, les vertes sont nouvelles.

## Modifier des cellules

Double-cliquez sur une cellule, ou appuyez sur {=enter} et tapez. {=tab} passe à la cellule suivante. Pour mettre la même valeur dans plusieurs
cellules, sélectionnez-les d’abord.

| | |
| --- | --- |
| {data.null} | Mettre à NULL |
| {data.default} | Mettre la valeur par défaut de la colonne |
| {data.choose} | Choisir dans une liste, pour les clés étrangères, les enums et les booléens |
| {data.sql} | Saisir du SQL au lieu d’une valeur, par exemple `now()` |
| {data.clone} | Ajouter une copie de la ligne |
| {data.delete} | Supprimer les lignes sélectionnées |
| {=secondary-z} | Annuler la dernière modification |

Le menu contextuel permet aussi de générer un UUID, de charger une cellule depuis un fichier ou de l’y enregistrer.

## Coller depuis un tableur

Copiez des cellules dans Excel ou une autre table et appuyez sur {=secondary-v}. Elles remplissent la table à partir de la cellule sélectionnée, et les
lignes qui manquent sont ajoutées.

## Envoyer
key: run

**Aperçu des modifications en attente** montre le SQL. La flèche verte, ou {run}, envoie tout en une transaction.

![Les instructions pour les modifications ci-dessus](edit-preview)

Si quelqu’un d’autre a modifié entre-temps une de vos cellules, ripgrip demande quelle valeur garder :

![Une cellule avec deux nouvelles valeurs](edit-newer)

**Annuler les modifications** abandonne ce qui n’est pas envoyé.

## Ce qui n’est pas modifiable

- Les vues, et les résultats qui lisent plusieurs tables
- Les résultats sans la clé primaire de leur table
- Les colonnes calculées

Les tables sans clé primaire se modifient aussi, tant que ripgrip peut distinguer leurs lignes.
