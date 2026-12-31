# Settings

![The page Appearance](settings)

## Find a setting #find
menu: ripgrip > Settings
key: settings

To find a setting, enter a word such as “dark” or “font” in the search field.

## Appearance #look

You can choose between the light theme, the dark theme and the system setting. You can also change the colors of each theme and the fonts.

ripgrip is available in English, German, Spanish, French, Korean, Japanese and Chinese. By default, the language of the operating system is used.

## Shortcuts

To change a shortcut, click it and press the new keys. You can assign several shortcuts to a command.

![The page Shortcuts](settings-shortcuts)

To use the shortcuts of DataGrip or VS Code, select them at the top of the page.

## Dates and numbers #formats

On the **Data** page, you can choose how dates, numbers and NULL are displayed. When you edit or copy data, the original values are used.

## Proxy

On the **Network** page, you can set up a SOCKS5 or HTTP proxy. The proxy is used for all connections except `localhost`. Connections over SSH use the settings in `~/.ssh/config`.

## Updates
menu: ripgrip > Check for Updates

On the **Version and Updates** page, you can see the version of ripgrip and install a new one. ripgrip checks for new versions once a day.

To install new versions automatically, select **Install automatically** under **New versions**. The update is installed when you quit ripgrip.

If you installed ripgrip from a `.deb` package, download the new version from the [download page](start#install).

## Export settings #move
menu: File > Export Settings

You can save your settings to a file and import them on another computer. The file contains the settings, templates, data sources and consoles. Passwords are not included.

## Diagnostic report #help
menu: Help > Save Diagnostic Report

You can save information that helps to find the cause of a problem to a file. The report contains the versions of ripgrip and the operating system, and recent messages. SQL and data values are not included.
