# Recherche

## Tables, consoles et fichiers
menu: Navigation > Aller à
key: go-to

{go-to} permet de trouver une table, une colonne, une console, un fichier récent, une commande ou un réglage à partir d’une partie de son nom.

![Les tables et les colonnes dont le nom contient cust](go-to)

## Commandes
menu: Aide > Rechercher une commande
key: commands

La liste contient toutes les commandes de ripgrip, y compris celles qui n’ont pas de raccourci ou de bouton.

## Texte dans les fichiers
menu: Modifier > Rechercher dans les fichiers
key: find-in-files

Cette commande effectue une recherche dans vos consoles et dans les dossiers du panneau **Fichiers**. Vous pouvez utiliser des expressions régulières.
{replace-in-files} ouvre la même fenêtre pour le remplacement. ripgrip affiche d’abord toutes les occurrences, et vous pouvez en exclure certaines.

## Valeurs dans les tables
menu: Modifier > Rechercher dans les données
key: find-in-data

Cette commande recherche une valeur dans les lignes de toutes les tables.

![Trois produits avec le mot lamp](find-in-data)

ripgrip exécute une requête par table. La durée et le nombre de lignes par table sont limités. Dans les très grandes tables, certaines occurrences
peuvent donc manquer.

: Cette recherche n’est disponible que pour les bases de données SQL. Les colonnes binaires sont ignorées.

## Positions précédente et suivante
key: back forward

{back} revient à la position précédente. {last-edit} revient à l’endroit de la dernière modification.

## Signets
menu: Navigation > Basculer le signet
key: bookmark

Vous pouvez placer un signet sur une ligne ou sur un onglet. Les signets sont répertoriés dans le panneau **Signets**, où vous pouvez leur ajouter des
notes.
