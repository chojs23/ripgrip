# Explorateur de bases de données

L’explorateur affiche les tables, les colonnes, les clés, les index et les routines de chaque source de données sous forme d’arborescence.

![Une table et ses colonnes dans l’explorateur](explorer)

## Ouverture des objets
key: explorer

Double-cliquez sur une table ou appuyez sur {=enter} pour ouvrir ses données. Appuyez sur {=shift-enter} pour l’ouvrir à côté de l’onglet actuel, ou
sur {explorer.ddl} pour afficher le SQL qui la crée.

Toutes les autres commandes se trouvent dans le menu contextuel.

![Le menu contextuel d’une table](table-menu)

**Nouvelle instruction** crée une instruction `SELECT`, `INSERT` ou `UPDATE` avec toutes les colonnes. Vous pouvez aussi faire glisser des tables et
des colonnes dans une console pour y insérer leur nom.

## Filtre
key: explorer.filter

Appuyez sur {explorer.filter} et saisissez une partie d’un nom. L’arborescence n’affiche que les éléments correspondants.

![Le filtre avec le texte cust](explorer-filter)

Si vous tapez du texte lorsque l’arborescence a le focus, la sélection passe à l’élément correspondant suivant sans que l’arborescence soit filtrée.

## Choix des bases de données et des schémas
where: Clic droit > Choisir les schémas

Le nombre affiché à côté d’une base de données, par exemple « 3 sur 6 », indique combien de ses schémas sont affichés. Cliquez dessus pour choisir les
schémas. Les schémas système tels que `pg_catalog`, `mysql` et `sys` figurent dans la liste, mais ne sont pas affichés par défaut.

![La liste des schémas d’une base de données](schemas)

Les schémas masqués n’apparaissent pas non plus dans [Aller à](search#go-to). La complétion continue de les proposer.

## Options d’affichage

Cliquez sur le bouton en forme d’œil pour afficher ou masquer les dossiers des tables et des colonnes, les dossiers vides, les types et les
commentaires, ou pour trier les colonnes par nom.

## Actualisation
key: reload

ripgrip charge la structure une fois et la met à jour après les modifications que vous effectuez dans ripgrip. Pour charger les modifications
effectuées ailleurs, cliquez dans l’explorateur et appuyez sur {reload}.
