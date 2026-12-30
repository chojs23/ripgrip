# Explorateur de bases de données

L’explorateur affiche les tables, les colonnes, les clés, les index, les déclencheurs, les routines et les autres objets de vos sources de données sous forme d’arborescence.

![Une table et ses colonnes dans l’explorateur](explorer)

## Ouvrir des objets
key: explorer

Pour afficher les données d’une table, double-cliquez dessus ou appuyez sur {=enter}. Pour l’ouvrir à côté de l’onglet actuel, appuyez sur {=shift-enter}. Pour afficher le SQL qui crée la table (DDL), appuyez sur {explorer.ddl}.

Faites un clic droit sur une table pour voir les autres commandes disponibles.

![Le menu contextuel d’une table](table-menu)

La commande **Nouvelle instruction** vous permet de créer une instruction `SELECT`, `INSERT` ou `UPDATE` qui contient toutes les colonnes. Si vous faites glisser une table ou une colonne dans une console, son nom y est inséré. Pour copier le nom d’une table avec son schéma, appuyez sur {explorer.copy-full-name}.

## Filtrer l’arborescence
key: explorer.filter

Appuyez sur {explorer.filter} et saisissez une partie d’un nom ou seulement quelques-unes de ses lettres. Par exemple, `cstm` trouve `customers`.

![Le filtre avec le texte cust](explorer-filter)

Vous pouvez aussi trouver un élément sans filtrer l’arborescence. Cliquez dans l’arborescence et saisissez un nom pour sélectionner l’élément correspondant suivant.

## Choisir les bases de données et les schémas
where: Clic droit > Choisir les schémas

Cliquez sur le nombre situé à côté du nom d’une base de données, puis sélectionnez les schémas voulus.

![La liste des schémas d’une base de données](schemas)

Les schémas système tels que `pg_catalog`, `mysql` et `sys` sont masqués par défaut. Si vous en avez besoin, sélectionnez-les dans la liste.

Pour choisir les schémas par leur nom, saisissez un modèle tel que `app_*, public` dans **Schémas**, sur la page [Options](data-sources#options) de la source de données.

Les schémas masqués ne sont pas chargés. Leurs tables n’apparaissent donc pas dans [Aller à](search#go-to). La complétion ne les propose que dans une console qui utilise le schéma.

## Options d’affichage

Cliquez sur le bouton en forme d’œil pour modifier les options suivantes :

- Regrouper les tables et les colonnes dans des dossiers
- Afficher les dossiers vides
- Afficher les types et les commentaires
- Trier les colonnes par nom

## Actualiser l’explorateur
key: reload

La structure d’une base de données est chargée lors de la première connexion. Si vous la modifiez dans ripgrip, l’explorateur est mis à jour. Si elle a été modifiée dans un autre programme, cliquez dans l’explorateur et appuyez sur {reload} pour l’actualiser. Pour actualiser un seul schéma ou une seule table, faites un clic droit sur l’élément et sélectionnez **Actualiser**.

Si **noms seulement** est affiché à côté d’un schéma, les colonnes sont chargées table par table. Pour les charger toutes, faites un clic droit sur le schéma et sélectionnez **Charger toutes les colonnes**.
