# 查找

## 查找表、控制台和文件
menu: 导航 > 转到
key: go-to

{go-to} 按名称的一部分查找表、列、控制台、最近的文件、命令和设置。

![名称中包含 cust 的表和列](go-to)

## 查找命令
menu: 帮助 > 查找命令
key: commands

列表中有 ripgrip 的全部命令，包括没有快捷键或按钮的命令。

## 在文件中查找
menu: 编辑 > 在文件中查找
key: find-in-files

此命令搜索控制台和**文件列表**面板中的文件夹，支持正则表达式。{replace-in-files} 打开同一个窗口来替换文本。ripgrip 会先列出全部匹配项，不想替换的可以排除。

## 在数据中查找
menu: 编辑 > 在数据中查找
key: find-in-data

此命令在所有表的行中查找一个值。

![包含 lamp 一词的三件商品](find-in-data)

ripgrip 对每张表运行一条查询，并限制每张表的时间和行数，因此可能漏掉大表中的匹配项。

: 只适用于 SQL 数据库，并跳过二进制列。

## 后退和前进
key: back forward

{back} 返回上一个位置，{forward} 前进到下一个位置，{last-edit} 转到上次编辑的位置。

## 书签
menu: 导航 > 添加或移除书签
key: bookmark

行和标签页都可以添加书签。**书签**面板列出书签，在那里可以添加备注。
