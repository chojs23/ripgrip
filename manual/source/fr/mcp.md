# Serveur MCP

Les outils d’IA tels que Claude Code et Cursor peuvent accéder à vos bases de données par l’intermédiaire du serveur MCP de ripgrip.

## Activation du serveur
menu: Fichier > Serveur MCP

1. Cochez **Activer le serveur MCP**.
2. Cochez les sources de données que les outils peuvent utiliser. Les outils ne voient pas les autres sources de données.
3. Cliquez sur **Configurer** à côté de votre outil, puis redémarrez l’outil.

![La boîte de dialogue du serveur MCP avec une source de données cochée](mcp)

Le bouton **Configurer** fonctionne avec Claude Code, Codex, Cursor et GitHub Copilot. Pour les autres outils, cliquez sur **Copier la config** et
collez le texte dans les réglages de l’outil.

ripgrip doit être ouvert pendant que vous utilisez l’outil.

## Fonctions disponibles

Les outils peuvent répertorier les sources de données et les tables, lire la structure des tables, exécuter des requêtes et afficher des plans
d’exécution. Une requête renvoie jusqu’à 1 000 lignes. ripgrip arrête les requêtes qui durent plus de 30 secondes.

ripgrip ne transmet pas les mots de passe. L’outil d’IA envoie les lignes d’une requête à son fournisseur.

## Autorisation des modifications

Choisissez **Lecture et écriture** à côté de la source de données. ripgrip affiche chaque instruction et l’exécute après votre confirmation. La touche
{=enter} ne lance pas l’exécution. Si vous ne répondez pas dans les 40 secondes, ripgrip refuse l’instruction.

: ripgrip analyse le texte de l’instruction et ne peut donc pas détecter les modifications que fait une fonction. Pour empêcher toute modification,
connectez-vous avec un utilisateur de base de données sans droit d’écriture.
