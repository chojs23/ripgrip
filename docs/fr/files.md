# Fichiers

## Ouvrir et enregistrer des fichiers
menu: Fichier > Ouvrir un fichier SQL
key: file.open file.save

Vous pouvez ouvrir des fichiers SQL, les modifier et les exécuter comme une console. Vous pouvez aussi faire glisser un fichier sur la fenêtre, ou l’ouvrir depuis un terminal ou un gestionnaire de fichiers. Sélectionnez en bas à droite de l’éditeur la source de données sur laquelle exécuter le fichier.

Si un autre programme modifie le fichier, celui-ci est rechargé automatiquement. Si vous l’avez également modifié dans ripgrip, vous pouvez choisir la version à conserver.

L’encodage et les fins de ligne du fichier sont affichés dans la barre d’état. Cliquez dessus pour les modifier.

## Dossiers
menu: Fichier > Attacher un dossier

Si vous attachez un dossier contenant des fichiers SQL, il s’affiche dans le panneau **Fichiers**. Vous pouvez y créer, renommer et supprimer des fichiers.

Pour toujours exécuter les fichiers SQL d’un dossier sur la même source de données, cliquez avec le bouton droit sur le dossier et sélectionnez **Source de données**. Vous pouvez aussi choisir la source de données d’un seul fichier.

## Interroger des fichiers de données
menu: Fichier > Interroger des fichiers de données

Vous pouvez interroger des fichiers Parquet, CSV et JSON avec SQL, sans les importer dans une base de données. Sélectionnez les fichiers, ou cliquez avec le bouton droit sur un fichier du panneau **Fichiers** et sélectionnez **Interroger avec SQL**. Vous pouvez aussi faire glisser un fichier Parquet sur la fenêtre.

![Une requête sur un fichier Parquet](data-files)

Les fichiers sont lus avec [DuckDB](databases#duckdb). Dans la requête, saisissez le chemin d’un fichier à la place d’une table. `*` remplace n’importe quelle partie du nom, par exemple `'/data/sales-*.parquet'`.

## Fichiers CSV sous forme de tableau

Vous pouvez modifier un fichier CSV sous forme de tableau. Ouvrez le fichier et cliquez sur **Modifier comme tableau**. Après avoir modifié des cellules ou ajouté et supprimé des lignes, appuyez sur {file.save} pour enregistrer le fichier.

: Toutes les lignes doivent avoir le même nombre de champs. La taille du fichier est limitée à 100 Mo.

## Versions précédentes
menu: Modifier > Versions précédentes

Vous pouvez restaurer des versions précédentes des consoles et des fichiers. Elles sont conservées pendant 30 jours, à raison d’une version par minute au maximum. Comparez une version précédente au texte actuel, puis restaurez certaines lignes ou tout le texte.

Pour restaurer un fichier supprimé, créez un fichier vide portant le même nom et ouvrez ses versions précédentes.

## Ligne de commande

Depuis un terminal, vous pouvez ouvrir, comparer et fusionner des fichiers, inspecter et formater du SQL, et gérer les sources de données.

```
ripgrip report.sql --line 20
ripgrip diff old.sql new.sql
ripgrip merge ours.sql theirs.sql base.sql merged.sql
ripgrip inspect queries/
ripgrip format report.sql
ripgrip sources
```

Pour afficher toutes les commandes et options, saisissez `ripgrip --help`.

Sous macOS, créez d’abord un lien vers le programme :

```
sudo ln -s /Applications/ripgrip.app/Contents/MacOS/ripgrip /usr/local/bin/ripgrip
```

Pour utiliser ripgrip comme éditeur de Git, saisissez la commande suivante :

```
git config --global core.editor "ripgrip --wait"
```

Pour résoudre les conflits de fusion de Git dans ripgrip, saisissez les commandes suivantes. Utilisez ensuite `git mergetool -t ripgrip`.

```
git config --global mergetool.ripgrip.cmd 'ripgrip merge "$LOCAL" "$REMOTE" "$BASE" "$MERGED"'
git config --global mergetool.ripgrip.trustExitCode true
```
