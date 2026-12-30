# Tables

Double-cliquez sur une table dans l’explorateur pour l’ouvrir. Chaque page affiche 500 lignes.

## Filtrage et tri

Saisissez une condition SQL dans le champ `WHERE`. ripgrip complète les noms des colonnes et des fonctions. Le bouton en forme d’horloge affiche les
20 dernières conditions de cette table.

![Le champ WHERE avec des suggestions](table-filter)

Cliquez sur le nom d’une colonne pour trier selon cette colonne, et cliquez de nouveau pour inverser l’ordre. Pour trier selon plusieurs colonnes,
maintenez la touche {=shift} enfoncée et cliquez sur la colonne suivante.

Vous pouvez aussi filtrer avec le menu contextuel :

- Pour n’afficher que les lignes qui ont la même valeur, faites un clic droit sur une cellule et choisissez **Filtrer par**.
- Pour choisir dans une liste de valeurs, faites un clic droit sur le nom d’une colonne et choisissez **Filtrer…**.

![Les valeurs d’une colonne avec le nombre de lignes](table-values)

Les résultats de requêtes ont aussi un champ de filtre, qui ne cherche que dans les lignes chargées.

## Pages

Changez de page avec les flèches en haut à gauche. Cliquez sur le nombre de lignes pour compter toutes les lignes. Le nombre de lignes par page se
règle dans **Réglages** > **Données**.

## Navigation par les clés étrangères
key: data.follow data.peek

{data.peek} ouvre sous la cellule la ligne à laquelle une clé étrangère fait référence. {data.follow} l’ouvre dans sa table. Les deux raccourcis
fonctionnent aussi dans l’autre sens, par exemple d’un client vers ses commandes.

![Le client d’une commande, affiché sous la cellule](table-peek)

Si la base de données n’a pas de clés étrangères, faites un clic droit sur la table dans l’explorateur et choisissez **Ajouter une clé étrangère
virtuelle…**. ripgrip enregistre lui-même les clés étrangères virtuelles et ne modifie pas la base de données. La complétion et les diagrammes les
utilisent aussi.

## Panneau de valeur et enregistrement

Les boutons en haut à droite ouvrent deux panneaux. **Afficher le panneau de valeur** montre la valeur complète de la cellule sélectionnée, met le
JSON en forme et affiche les images. **Afficher l’enregistrement** présente les colonnes de la ligne sélectionnée les unes sous les autres.

![L’enregistrement de la deuxième ligne](table-record)

**Transposer** intervertit les lignes et les colonnes de la table.

## Colonnes

Faites glisser le nom d’une colonne pour la déplacer, ou son bord pour changer sa largeur. Un double-clic sur le bord adapte la largeur au contenu.
Pour épingler ou masquer une colonne, faites un clic droit sur son nom. ripgrip enregistre cette disposition pour chaque table.

## Couleur des lignes

Faites un clic droit sur une cellule et choisissez **Couleur de la ligne** pour colorer toutes les lignes qui ont la même valeur.

![Des commandes avec une couleur par statut et quatre cellules sélectionnées](table-colors)

Pour colorer les nombres, cliquez sur le bouton en forme d’œil et choisissez **Colorer les nombres selon leur valeur**.

## Totaux

Sélectionnez plusieurs cellules pour voir leur nombre, leur somme, leur moyenne, leur minimum et leur maximum dans la barre d’outils.

## Rechargement
key: reload

Pour recharger la table à intervalles réguliers, cliquez sur le bouton en forme d’œil et choisissez l’intervalle dans **Actualiser automatiquement**.
ripgrip ne recharge pas la table tant qu’elle contient des modifications que vous n’avez pas envoyées.
