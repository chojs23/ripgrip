# Tables

Double-cliquez sur une table dans l’explorateur pour afficher ses données. Par défaut, chaque page contient 500 lignes.

## Filtrer et trier

Pour n’afficher que certaines lignes, saisissez une condition SQL telle que `status = 'paid'` dans le champ `WHERE`. Les noms de colonnes et de fonctions sont suggérés au cours de la saisie. Cliquez sur le bouton en forme d’horloge pour afficher les 20 dernières conditions utilisées pour cette table.

![Le champ WHERE avec des suggestions](table-filter)

Cliquez sur le nom d’une colonne pour trier les lignes par ordre croissant. Cliquez une deuxième fois pour les trier par ordre décroissant, et une troisième fois pour supprimer le tri. Pour trier selon plusieurs colonnes, maintenez la touche {=shift} enfoncée et cliquez sur la colonne suivante.

Vous pouvez aussi filtrer sans saisir de condition :

- Pour n’afficher que les lignes qui ont la même valeur, faites un clic droit sur une cellule et sélectionnez **Filtrer par**.
- Pour sélectionner des valeurs dans une liste, faites un clic droit sur le nom d’une colonne et sélectionnez **Filtrer…**.

![Les valeurs d’une colonne avec le nombre de lignes](table-values)

Les résultats de requêtes disposent aussi d’un champ de filtre. Ce filtre ne s’applique qu’aux lignes déjà chargées.

## Pages

Pour changer de page, cliquez sur les flèches en haut à gauche. Cliquez sur le nombre de lignes pour compter toutes les lignes de la table, aller à la dernière page ou modifier le nombre de lignes par page. Pour le modifier dans toutes les tables, accédez à **Réglages** > **Données**.

## Suivre les clés étrangères
key: data.follow data.peek

Vous pouvez afficher la ligne à laquelle une clé étrangère fait référence.

- Appuyez sur {data.peek} pour afficher la ligne référencée sous la cellule.
- Appuyez sur {data.follow} pour ouvrir la ligne dans la table référencée.

Cela fonctionne aussi dans l’autre sens. Par exemple, vous pouvez afficher les commandes d’un client à partir de la ligne de ce client.

![Le client d’une commande, affiché sous la cellule](table-peek)

Si la base de données ne contient pas de clés étrangères, vous pouvez ajouter des clés étrangères virtuelles. Faites un clic droit sur la table dans l’explorateur et sélectionnez **Ajouter une clé étrangère virtuelle…**. Les clés étrangères virtuelles sont enregistrées uniquement dans ripgrip. Elles sont également utilisées par la complétion et dans les diagrammes.

## Colonnes et vues virtuelles
where: Clic droit sur une table > Ajouter une colonne virtuelle

Vous pouvez ajouter une colonne dont les valeurs sont calculées par une expression SQL, comme `price * amount`.

Pour enregistrer une requête en tant que vue, faites un clic droit sur un schéma et sélectionnez **Ajouter une vue virtuelle…**. Les colonnes et les vues virtuelles sont uniquement enregistrées dans ripgrip.

## Panneau de valeur et enregistrement

Cliquez sur les boutons en haut à droite pour ouvrir les panneaux suivants :

- **Afficher le panneau de valeur** affiche la valeur complète de la cellule sélectionnée. Le JSON est mis en forme, et les images sont affichées directement.
- **Afficher l’enregistrement** présente les colonnes de la ligne sélectionnée les unes sous les autres.

![L’enregistrement de la deuxième ligne](table-record)

Pour intervertir les lignes et les colonnes de toute la table, sélectionnez **Transposer**.

## Colonnes

Vous pouvez modifier l’affichage des colonnes. Les changements sont enregistrés pour chaque table.

- Pour modifier l’ordre, faites glisser le nom d’une colonne.
- Pour modifier la largeur, faites glisser le bord de la colonne. Double-cliquez sur le bord pour adapter la largeur au contenu.
- Pour épingler ou masquer une colonne, faites un clic droit sur son nom.
- Pour chercher des colonnes dans une table large, ou pour en afficher, masquer et déplacer plusieurs, appuyez sur {data.columns}. Vous pouvez aussi y copier les noms et les types des colonnes.

## Couleur des lignes

Vous pouvez mettre en évidence les lignes qui contiennent une certaine valeur. Faites un clic droit sur une cellule et sélectionnez **Couleur de la ligne** pour appliquer une couleur à toutes les lignes qui ont la même valeur.

![Des commandes avec une couleur par statut et quatre cellules sélectionnées](table-colors)

Pour colorer les nombres en fonction de leur valeur, cliquez sur le bouton en forme d’œil et sélectionnez **Colorer les nombres selon leur valeur**.

## Totaux

Si vous sélectionnez plusieurs cellules, leur nombre, leur somme, leur moyenne, leur minimum et leur maximum s’affichent dans la barre d’outils.

## Recharger une table
key: reload

Pour recharger une table à intervalles réguliers, cliquez sur le bouton en forme d’œil et sélectionnez un intervalle dans **Actualiser automatiquement**. La table n’est pas rechargée tant qu’elle contient des modifications que vous n’avez pas envoyées.
