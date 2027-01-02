# Serveur MCP

Le serveur MCP permet à des outils d’IA tels que Claude Code et Cursor d’interroger les bases de données que vous avez ajoutées à ripgrip. Il est désactivé par défaut.

## Activer le serveur
menu: Fichier > Serveur MCP

1. Cochez **Activer le serveur MCP**.
2. Cochez les sources de données que les outils d’IA peuvent utiliser.
3. Cliquez sur **Configurer** à côté de votre outil d’IA.
4. Redémarrez l’outil d’IA.

![La boîte de dialogue du serveur MCP avec une source de données cochée](mcp)

Le bouton **Configurer** est disponible pour Claude Code, Codex, Cursor et GitHub Copilot. Pour connecter un autre outil, cliquez sur **Copier la config** et collez le texte copié dans les réglages de l’outil.

ripgrip doit être ouvert pendant que vous utilisez l’outil d’IA.

## Fonctions disponibles

Les outils d’IA peuvent effectuer les opérations suivantes :

- Répertorier les sources de données et les tables
- Consulter la structure des tables
- Exécuter des requêtes
- Afficher des plans d’exécution

Chaque requête renvoie 1 000 lignes au maximum. Les requêtes qui durent plus de 30 secondes sont arrêtées.

Les mots de passe ne sont pas transmis aux outils d’IA. Les données renvoyées par une requête sont envoyées au fournisseur de l’outil d’IA.

Les outils d’IA peuvent aussi interroger les autres bases de données du serveur d’une source de données cochée, si son utilisateur de base de données y a accès.

## Autoriser les modifications

Par défaut, les outils d’IA peuvent uniquement lire les données. Pour autoriser aussi les modifications, sélectionnez **Lecture et écriture** à côté de la source de données.

Lorsqu’un outil d’IA tente de modifier des données, l’instruction s’affiche dans une boîte de dialogue. Si vous ne répondez pas dans les 40 secondes, la demande est refusée.

: Seul le texte de l’instruction est vérifié. Les modifications effectuées à l’intérieur d’une fonction ne peuvent donc pas être détectées. Pour exclure toute modification, connectez-vous avec un utilisateur de base de données sans droit d’écriture.
