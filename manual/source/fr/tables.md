# Tables

Double-cliquez sur une table dans l’explorateur pour l’ouvrir. Chaque page affiche 500 lignes.

## Filtrage et tri

Saisissez une condition SQL dans le champ `WHERE`. ripgrip complète les noms des colonnes et des fonctions. Le bouton en forme d’horloge affiche les
20 dernières conditions utilisées pour cette table.

![Le champ WHERE avec des suggestions](table-filter)

Cliquez sur le nom d’une colonne pour trier selon cette colonne, et cliquez de nouveau pour inverser l’ordre. Pour trier selon plusieurs colonnes,
maintenez la touche {=shift} enfoncée et cliquez sur la colonne suivante.

Vous pouvez aussi filtrer à l’aide du menu contextuel :

- Pour n’afficher que les lignes qui ont la même valeur, faites un clic droit sur une cellule et choisissez **Filtrer par**.
- Pour choisir dans une liste de valeurs, faites un clic droit sur le nom d’une colonne et choisissez **Filtrer…**.

![Les valeurs d’une colonne avec le nombre de lignes](table-values)

Les résultats de requêtes ont également un champ de filtre, mais la recherche se limite aux lignes chargées.

## Pages

Les flèches en haut à gauche permettent de changer de page. Cliquez sur le nombre de lignes pour compter toutes les lignes. Vous pouvez modifier le
nombre de lignes par page dans **Réglages** > **Données**.

## Navigation par les clés étrangères
key: data.follow data.peek

{data.peek} affiche sous la cellule la ligne à laquelle une clé étrangère fait référence. {data.follow} ouvre cette ligne dans sa table. Ces
raccourcis fonctionnent aussi dans l’autre sens, par exemple pour passer d’un client à ses commandes.

![Le client d’une commande, affiché sous la cellule](table-peek)

Si la base de données n’a pas de clés étrangères, faites un clic droit sur la table dans l’explorateur et choisissez **Ajouter une clé étrangère
virtuelle…**. Les clés étrangères virtuelles sont enregistrées uniquement dans ripgrip. La complétion et les diagrammes les utilisent également.

## Panneau de valeur et enregistrement

Les boutons en haut à droite ouvrent deux panneaux. **Afficher le panneau de valeur** montre la valeur complète de la cellule sélectionnée. Le JSON
est mis en forme et les images sont affichées. **Afficher l’enregistrement** présente la ligne sélectionnée verticalement.

![L’enregistrement de la deuxième ligne](table-record)

**Transposer** intervertit les lignes et les colonnes de la table.

## Colonnes

Pour déplacer une colonne, faites glisser son nom. Pour modifier sa largeur, faites glisser son bord, ou double-cliquez sur celui-ci pour adapter la
largeur au contenu. Pour épingler ou masquer une colonne, faites un clic droit sur son nom. Cette disposition est enregistrée pour chaque table.

## Couleur des lignes

Faites un clic droit sur une cellule et choisissez **Couleur de la ligne** pour colorer toutes les lignes qui ont la même valeur.

![Des commandes avec une couleur par statut et quatre cellules sélectionnées](table-colors)

Pour que la couleur des nombres dépende de leur grandeur, cliquez sur le bouton en forme d’œil et choisissez **Colorer les nombres selon leur
valeur**.

## Totaux

Lorsque vous sélectionnez plusieurs cellules, la barre d’outils affiche leur nombre ainsi que la somme, la moyenne, le minimum et le maximum de leurs
valeurs.

## Rechargement
key: reload

Pour recharger la table à intervalles réguliers, cliquez sur le bouton en forme d’œil et choisissez un intervalle dans **Actualiser automatiquement**.
La table n’est pas rechargée tant qu’elle contient des modifications que vous n’avez pas envoyées.
