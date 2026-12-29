# Glossaire
Les mots qu’emploient ce manuel et ripgrip.

Clé étrangère virtuelle #virtual-foreign-key
: Un lien entre deux tables que [seul ripgrip connaît](tables#follow).

Console
: Un texte SQL rattaché à une source de données et enregistré automatiquement. Voir [Console de requêtes](console).

DDL
: Le SQL qui crée une table, une vue ou un autre objet. DDL signifie data definition language, langage de définition de données.

Dialecte #dialect
: La variante de SQL que parle une base de données. ripgrip la choisit d’après la source de données.

Dossier attaché #attached-folder
: Un dossier de votre ordinateur affiché dans le panneau [Fichiers](files#folders).

Envoyer #submit
: Écrire toutes les modifications en attente dans la base de données.

Instruction #statement
: Une commande SQL complète, jusqu’à son point-virgule.

MCP
: Model Context Protocol, le protocole par lequel les outils d’IA utilisent d’autres programmes. Voir [Serveur MCP](mcp).

Modèle #template
: Un morceau de SQL avec des emplacements à remplir, inséré par [un nom court](editor#templates).

Modifications en attente #pending-changes
: Les modifications d’une table qui ne sont pas encore [envoyées](editing#submit).

Paramètre #parameter
: Un emplacement dans une requête, comme `:name`, dont ripgrip demande la valeur [à l’exécution](console#parameters).

Plan d’exécution #plan
: Les étapes que suit un serveur pour répondre à une requête. Voir [Plans d’exécution](plans).

Schéma #schema
: Un groupe de tables qui porte un nom dans une base de données. Dans MySQL, schéma et base de données sont la même chose.

Session
: Une connexion au serveur, avec ses propres réglages, tables temporaires et transaction.

Source de données #data-source
: Une connexion enregistrée à une base de données. Voir [Sources de données](data-sources).

Source jointe #joined-data-source
: Une source de données qui lit dans plusieurs autres [en une seule requête](data-sources#joined).

Transaction
: Plusieurs instructions qui prennent effet ensemble ou pas du tout.

Verrou #lock
: Ce qu’une session pose sur une table ou une ligne pour que d’autres ne la modifient pas en même temps. Voir [Verrous](status#locks).
