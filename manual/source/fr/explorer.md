# Explorateur de bases de données
À gauche, le panneau **Bases de données** montre toutes vos bases, avec leurs tables, colonnes, clés, index et routines.

![Une table et ses colonnes dans l’explorateur](explorer)

## Ouvrir
key: explorer

Un double-clic sur une table ouvre ses données, comme {=enter}. {=shift-enter} l’ouvre à côté de l’onglet actuel. {explorer.ddl} montre le SQL
qui la crée.

Le clic droit donne tout le reste. Le menu indique aussi les raccourcis.

![Le menu contextuel d’une table](table-menu)

**Nouvelle instruction** prépare un `SELECT`, un `INSERT` ou un `UPDATE` avec toutes les colonnes. Vous pouvez aussi glisser des tables et des
colonnes dans une console. Si plusieurs sont sélectionnées, elles arrivent sous forme de liste.

## Filtrer
key: explorer.filter

{explorer.filter} place le curseur dans le filtre. L’arbre ne montre plus que ce qui correspond, avec les lettres trouvées en évidence.

![Le filtre avec le texte cust](explorer-filter)

Vous pouvez aussi taper directement quand l’arbre a le focus. La sélection saute alors à la ligne suivante qui correspond, sans rien masquer.

## Choisir les bases et les schémas
where: Clic droit > Choisir les schémas

À côté d’une base figure le nombre de schémas affichés, par exemple « 3 sur 6 ». Un clic dessus ouvre la liste. Les schémas du système, comme
`pg_catalog`, `mysql` ou `sys`, y sont aussi, mais pas cochés.

![La liste des schémas d’une base de données](schemas)

Ce que vous masquez ici l’est aussi dans [Aller à](search#go-to). La complétion le connaît toujours.

## Options d’affichage

L’œil en haut change l’aspect de l’arbre : dossiers pour les tables et les colonnes, dossiers vides, types et commentaires, tri des colonnes
par nom.

## Actualiser
key: reload

ripgrip lit la structure une fois et suit ses propres modifications. Si quelqu’un d’autre a changé quelque chose, appuyez sur {reload} quand
l’explorateur a le focus.
