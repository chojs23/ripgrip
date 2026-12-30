# Explorateur de bases de données

L’explorateur affiche les tables, les colonnes, les clés, les index et les routines de chaque source de données sous forme d’arborescence.

![Une table et ses colonnes dans l’explorateur](explorer)

## Ouverture des objets
key: explorer

Double-cliquez sur une table ou appuyez sur {=enter} pour ouvrir ses données. Avec {=shift-enter}, la table s’ouvre à côté de l’onglet actuel.
{explorer.ddl} affiche le SQL qui la crée.

Les autres commandes se trouvent dans le menu contextuel.

![Le menu contextuel d’une table](table-menu)

**Nouvelle instruction** crée une instruction `SELECT`, `INSERT` ou `UPDATE` avec toutes les colonnes. Vous pouvez aussi faire glisser des tables et
des colonnes dans une console pour y insérer leur nom.

## Filtre
key: explorer.filter

Appuyez sur {explorer.filter} et saisissez une partie d’un nom. L’arborescence n’affiche que les éléments correspondants.

![Le filtre avec le texte cust](explorer-filter)

Si vous tapez du texte lorsque l’arborescence a le focus, ripgrip sélectionne l’élément correspondant suivant sans filtrer l’arborescence.

## Choix des bases de données et des schémas
where: Clic droit > Choisir les schémas

À côté d’une base de données, un nombre tel que « 3 sur 6 » indique combien de ses schémas figurent dans l’arborescence. Cliquez dessus pour choisir
les schémas. La liste contient aussi les schémas système tels que `pg_catalog`, `mysql` et `sys`, que l’arborescence n’affiche pas par défaut.

![La liste des schémas d’une base de données](schemas)

[Aller à](search#go-to) ne trouve pas les schémas que vous masquez. La complétion continue de les proposer.

## Options d’affichage

Cliquez sur le bouton en forme d’œil pour afficher ou masquer les dossiers des tables et des colonnes, les dossiers vides, les types et les
commentaires, ou pour trier les colonnes par nom.

## Actualisation
key: reload

ripgrip charge la structure une fois, puis la met à jour lorsque vous la modifiez dans ripgrip. Pour charger les modifications faites ailleurs,
cliquez dans l’explorateur et appuyez sur {reload}.
