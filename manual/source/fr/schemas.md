# Tables et schémas

## Modification d’une table
where: Clic droit sur une table > Modifier la table
key: explorer.modify

La boîte de dialogue a des onglets séparés pour les colonnes, les index et les clés étrangères. En bas, vous voyez le SQL des modifications. Pour
créer une table, faites un clic droit sur un schéma et choisissez **Nouvelle table…**. La même boîte de dialogue s’ouvre.

![Une nouvelle colonne et l’instruction qui l’ajoute](modify-table)

SQLite ne peut pas modifier tous les éléments d’une table existante. Si nécessaire, ripgrip crée une nouvelle table, y copie les lignes et remplace
l’ancienne table.

## Renommage, vidage et suppression
key: explorer.rename explorer.drop

ripgrip affiche le SQL et demande une confirmation avant de l’exécuter. Pour supprimer plusieurs objets, sélectionnez-les tous d’abord. ripgrip les
supprime dans l’ordre qu’imposent les clés étrangères.

## Vues et routines

**Nouvelle vue dans la console** ouvre une console avec une instruction qui crée une vue. **Appeler dans la console** crée une instruction qui appelle
la routine. Lorsque vous exécutez cette instruction, ripgrip demande les arguments.

Pour modifier une vue ou une routine, appuyez sur {explorer.ddl} afin d’ouvrir son DDL et choisissez **DDL vers la console**. Modifiez ensuite
l’instruction et exécutez-la.

## Modification des grandes tables

ripgrip affiche un [avertissement](safe-changes#risky) avant d’exécuter une modification qui bloquerait d’autres utilisateurs.
