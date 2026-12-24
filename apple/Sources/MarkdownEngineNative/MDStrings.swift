import Foundation

/// Words the views show (context menu). They follow the app's language through `localize`:
/// by default English, or Simplified Chinese when the app runs in Chinese
/// (`Bundle.main.preferredLocalizations`), without relying on this package's resources. Hosts
/// with their own localisation set `localize` to their lookup.
public enum MDStrings {
    public static var localize: (String) -> String = { key in
        guard Bundle.main.preferredLocalizations.first?.hasPrefix("zh") == true else { return key }
        return zhHans[key] ?? key
    }

    /// Every key the views use, with its Simplified Chinese text.
    public static let zhHans: [String: String] = [
        "Properties": "属性",
        "No Guesses Found": "没有拼写建议",
        "Ignore Spelling": "忽略拼写",
        "Learn Spelling": "记住拼写",
        "Cut": "剪切",
        "Copy": "拷贝",
        "Paste": "粘贴",
        "Select All": "全选",
        "Table": "表格",
        "Insert Row Above": "在上方插入行",
        "Insert Row Below": "在下方插入行",
        "Insert Column Left": "在左侧插入列",
        "Insert Column Right": "在右侧插入列",
        "Delete Row": "删除行",
        "Delete Column": "删除列",
        "Move Row Up": "上移行",
        "Move Row Down": "下移行",
        "Move Column Left": "左移列",
        "Move Column Right": "右移列",
        "Merge Right": "向右合并",
        "Merge Down": "向下合并",
        "Unmerge Cells": "拆分单元格",
        "Align Column": "列对齐",
        "Align Left": "左对齐",
        "Align Center": "居中",
        "Align Right": "右对齐",
        "No Alignment": "不指定对齐",
        "Don't Wrap Column": "本列不换行",
        "Hide": "遮住",
        "Unhide": "取消遮住",
        "Fold All": "全部折叠",
        "Unfold All": "全部展开",
    ]
}

func MDL(_ key: String) -> String { MDStrings.localize(key) }
