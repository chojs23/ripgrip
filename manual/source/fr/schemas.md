# Tables et schémas
Créer et modifier la structure dans une fenêtre, et voir le SQL avant de l’exécuter.

## Modifier une table
where: Clic droit sur une table > Modifier la table
key: explorer.modify

Les colonnes, les index et les clés étrangères ont chacun leur onglet. Le SQL en bas montre toujours la différence avec la table actuelle.
**Nouvelle table…**, dans le menu d’un schéma, ouvre la même fenêtre.

![Une nouvelle colonne, et l’instruction qui l’ajoute](modify-table)

SQLite ne peut pas modifier toutes les parties d’une table. Dans ces cas, ripgrip crée une nouvelle table, copie les lignes et échange les deux.

## Renommer, vider et supprimer
key: explorer.rename explorer.drop

Ces commandes montrent aussi leur SQL et demandent avant de l’exécuter. Pour supprimer plusieurs objets, sélectionnez-les d’abord. ripgrip trouve un
ordre compatible avec les clés étrangères.

## Vues et routines

**Nouvelle vue dans la console** ouvre une console avec un modèle. **Appeler dans la console** écrit l’appel d’une routine, dont les arguments sont
demandés à l’exécution.

Pour modifier une vue ou une routine, ouvrez son DDL avec {explorer.ddl}, choisissez **DDL vers la console** et exécutez la nouvelle version.

## Avant de modifier une grande table

Si une modification devait faire attendre les autres, ripgrip [demande d’abord](safe-changes#risky).
