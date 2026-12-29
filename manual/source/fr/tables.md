# Tables
Un double-clic sur une table dans l’explorateur affiche ses lignes, 500 à la fois.

## Filtrer et trier

Tapez une condition derrière `WHERE`, comme en SQL. Le champ suggère des colonnes et des fonctions, et l’horloge garde les 20 dernières conditions de
cette table.

![Le champ WHERE, avec des suggestions](table-filter)

Un clic sur un nom de colonne trie, un second clic inverse l’ordre. Avec {=shift}, une deuxième colonne s’ajoute au tri.

Deux autres moyens sont souvent plus rapides :

- Un clic droit sur une cellule, puis **Filtrer par**, pour toutes les lignes de même valeur.
- Un clic droit sur un nom de colonne, puis **Filtrer…**, pour la liste de ses valeurs.

![Les valeurs d’une colonne, avec le nombre de lignes](table-values)

Les résultats de requêtes ont aussi un champ de filtre. Il ne cherche que dans les lignes chargées.

## Pages

Les flèches en haut à gauche changent de page. Un clic sur le nombre de lignes les compte toutes. Le nombre de lignes par page se règle dans
**Réglages** > **Données**.

## Suivre les clés étrangères
key: data.follow data.peek

{data.peek} montre la ligne derrière une clé étrangère sans quitter la table. {data.follow} y va. Les deux fonctionnent aussi dans l’autre sens, d’un
client vers ses commandes.

![Le client d’une commande, sous la cellule](table-peek)

Si la base n’a pas de clés étrangères, ajoutez les vôtres : clic droit sur la table dans l’explorateur, puis **Ajouter une clé étrangère virtuelle…**.
Seul ripgrip la connaît. La complétion et les diagrammes s’en servent aussi.

## Longues valeurs et lignes larges

Les deux boutons en haut à droite ouvrent un panneau à côté de la table. **Afficher le panneau de valeur** donne le texte complet d’une cellule, avec le
JSON mis en forme et les images affichées. **Afficher l’enregistrement** présente la ligne de haut en bas.

![L’enregistrement de la deuxième ligne](table-record)

**Transposer** échange les lignes et les colonnes de toute la table.

## Colonnes

Glissez un nom de colonne pour la déplacer et son bord pour changer sa largeur. Un double-clic sur le bord ajuste la largeur au contenu. Le menu contextuel du
nom permet d’épingler une colonne à gauche ou de la masquer. ripgrip retient cette disposition pour chaque table.

## Couleurs

Un clic droit sur une cellule, puis **Couleur de la ligne**, colore toutes les lignes de même valeur, par exemple pour chaque statut.

![Des commandes avec une couleur par statut, et quatre cellules sélectionnées](table-colors)

**Colorer les nombres selon leur valeur**, dans le menu de l’œil, transforme les nombres en carte de chaleur.

## Totaux

Quand plusieurs cellules sont sélectionnées, la barre d’outils en indique le nombre, la somme, la moyenne, la plus petite et la plus grande valeur.

## Recharger
key: reload

**Actualiser automatiquement**, dans le menu de l’œil, le fait toutes les quelques secondes. L’actualisation attend tant qu’il reste des
modifications à envoyer.
