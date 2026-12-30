# Recherche

## Tables, consoles et fichiers
menu: Navigation > Aller à
key: go-to

Avec {go-to}, vous trouvez une table, une colonne, une console, un fichier récent, une commande ou un réglage à partir d’une partie de son nom.

![Les tables et les colonnes dont le nom contient cust](go-to)

## Commandes
menu: Aide > Rechercher une commande
key: commands

La liste contient toutes les commandes de ripgrip, y compris celles sans raccourci ni bouton.

## Texte dans les fichiers
menu: Modifier > Rechercher dans les fichiers
key: find-in-files

Cette commande parcourt vos consoles et les dossiers du panneau **Fichiers**. Vous pouvez utiliser des expressions régulières. Pour remplacer du
texte, ouvrez la même fenêtre avec {replace-in-files}. ripgrip affiche d’abord toutes les occurrences, et vous pouvez en exclure une partie.

## Valeurs dans les tables
menu: Modifier > Rechercher dans les données
key: find-in-data

Cette commande recherche une valeur dans les lignes de toutes les tables.

![Trois produits avec le mot lamp](find-in-data)

ripgrip exécute une requête par table. Il limite la durée et le nombre de lignes par table et peut donc manquer des occurrences dans les grandes
tables.

: Cette recherche ne fonctionne qu’avec les bases de données SQL et ignore les colonnes binaires.

## Positions précédente et suivante
key: back forward

{back} vous ramène à la position précédente, et {forward} à la suivante. {last-edit} mène à l’endroit de votre dernière modification.

## Signets
menu: Navigation > Basculer le signet
key: bookmark

Vous pouvez placer des signets sur des lignes et des onglets. Le panneau **Signets** en contient la liste, et vous pouvez y ajouter des notes.
