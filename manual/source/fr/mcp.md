# Serveur MCP

Les outils d’IA tels que Claude Code et Cursor peuvent accéder à vos bases de données par l’intermédiaire du serveur MCP de ripgrip.

## Activation du serveur
menu: Fichier > Serveur MCP

1. Cochez **Activer le serveur MCP**.
2. Cochez les sources de données que les outils peuvent utiliser. Les outils ne voient pas les autres sources de données.
3. Cliquez sur **Configurer** à côté de votre outil, puis redémarrez l’outil.

![La boîte de dialogue du serveur MCP avec une source de données cochée](mcp)

Le bouton **Configurer** est disponible pour Claude Code, Codex, Cursor et GitHub Copilot. Pour les autres outils, cliquez sur **Copier la config** et
collez le texte dans les réglages de l’outil.

ripgrip doit être ouvert pendant que vous utilisez l’outil.

## Fonctions disponibles

Les outils peuvent répertorier les sources de données et les tables, lire la structure des tables, exécuter des requêtes et afficher des plans
d’exécution. Une requête renvoie au maximum 1 000 lignes et est arrêtée après 30 secondes.

Les mots de passe ne sont pas transmis. Les lignes renvoyées par une requête sont transmises au fournisseur de l’outil d’IA.

## Autorisation des modifications

Choisissez **Lecture et écriture** à côté de la source de données. ripgrip affiche chaque instruction et l’exécute après votre confirmation. La touche
{=enter} ne lance pas l’exécution. Si vous ne répondez pas dans les 40 secondes, l’instruction est refusée.

: ripgrip analyse le texte de l’instruction et ne peut donc pas détecter les modifications effectuées par une fonction. Pour empêcher toute
modification, connectez-vous avec un utilisateur de base de données qui n’a pas le droit d’écriture.
