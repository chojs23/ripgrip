# Serveur MCP
Permet à des outils d’IA comme Claude Code ou Cursor de consulter vos bases de données à travers ripgrip.

## L’activer
menu: Fichier > Serveur MCP

1. Cochez **Activer le serveur MCP**.
2. Cochez les sources de données que l’outil peut utiliser. Il ne voit pas les autres.
3. Cliquez sur **Configurer** à côté de votre outil, puis redémarrez-le.

![La fenêtre du serveur MCP, avec une source de données cochée](mcp)

ripgrip connaît Claude Code, Codex, Cursor et GitHub Copilot. Pour un autre outil, **Copier la config** copie ce qu’il lui faut.

ripgrip doit être ouvert pendant que l’outil s’en sert.

## Ce qu’un outil peut faire

Il peut lister les sources de données et les tables, lire leur structure, exécuter des requêtes et demander des plans. Une requête renvoie au plus 1 000
lignes et s’arrête après 30 secondes.

Vos mots de passe ne sont jamais transmis. Ce qu’une requête lit part vers le service derrière l’outil : réfléchissez-y à deux fois pour les données de
vos clients.

## Autoriser l’écriture

Choisissez **Lecture et écriture** à côté d’une source de données. ripgrip vous montre alors chaque instruction et attend. {=enter} ne la confirme pas.
Sans réponse dans les 40 secondes, elle est refusée.

: Le contrôle se fonde sur le texte d’une instruction et ne voit pas ce qu’une fonction fait à l’intérieur. Le plus sûr est un utilisateur de base de
données sans droit d’écriture.
