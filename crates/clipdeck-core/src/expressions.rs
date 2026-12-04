//! 絵文字・顔文字・記号の静的データと検索
//!
//! データは全て `&'static` で持ち、起動時にもヒープ確保を行わない

use crate::model::ExpressionKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Smileys,
    People,
    Animals,
    Food,
    Travel,
    Activities,
    Objects,
    EmojiSymbols,
    Flags,
    Happy,
    Sad,
    Angry,
    Surprised,
    Love,
    Greeting,
    Apology,
    Animal,
    Action,
    Arrows,
    Math,
    Currency,
    JapanesePunctuation,
    Keys,
    Misc,
}

impl Category {
    pub const fn label_ja(self) -> &'static str {
        match self {
            Self::Smileys => "顔",
            Self::People => "人・ジェスチャー",
            Self::Animals => "動物・自然",
            Self::Food => "食べ物",
            Self::Travel => "旅行・場所",
            Self::Activities => "活動",
            Self::Objects => "物",
            Self::EmojiSymbols => "記号",
            Self::Flags => "旗",
            Self::Happy => "うれしい",
            Self::Sad => "かなしい",
            Self::Angry => "怒り",
            Self::Surprised => "驚き",
            Self::Love => "愛",
            Self::Greeting => "あいさつ",
            Self::Apology => "お詫び",
            Self::Animal => "動物",
            Self::Action => "動作",
            Self::Arrows => "矢印",
            Self::Math => "数学",
            Self::Currency => "通貨",
            Self::JapanesePunctuation => "約物",
            Self::Keys => "キー",
            Self::Misc => "その他",
        }
    }

    pub const fn label_en(self) -> &'static str {
        match self {
            Self::Smileys => "smileys",
            Self::People => "people",
            Self::Animals => "animals nature",
            Self::Food => "food",
            Self::Travel => "travel places",
            Self::Activities => "activities",
            Self::Objects => "objects",
            Self::EmojiSymbols => "symbols",
            Self::Flags => "flags",
            Self::Happy => "happy",
            Self::Sad => "sad",
            Self::Angry => "angry",
            Self::Surprised => "surprised",
            Self::Love => "love",
            Self::Greeting => "greeting",
            Self::Apology => "apology",
            Self::Animal => "animal",
            Self::Action => "action",
            Self::Arrows => "arrows",
            Self::Math => "math",
            Self::Currency => "currency",
            Self::JapanesePunctuation => "japanese punctuation",
            Self::Keys => "keys keyboard",
            Self::Misc => "misc",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpressionEntry {
    pub value: &'static str,
    /// 空白区切りの日本語キーワード
    pub ja: &'static str,
    /// 空白区切りの英語キーワード（小文字）
    pub en: &'static str,
    pub category: Category,
}

macro_rules! entries {
    ($( $cat:ident $value:literal $ja:literal $en:literal ;)*) => {
        &[$( ExpressionEntry { value: $value, ja: $ja, en: $en, category: Category::$cat }, )*]
    };
}

pub static EMOJI: &[ExpressionEntry] = entries! {
    Smileys "😀" "にっこり 笑顔 えがお" "grinning smile happy";
    Smileys "😃" "笑顔 うれしい" "smiley happy";
    Smileys "😄" "笑顔 にこにこ" "smile happy";
    Smileys "😁" "にやり 歯を見せる" "grin beaming";
    Smileys "😆" "大笑い わらい" "laughing";
    Smileys "😅" "冷や汗 苦笑い あせ" "sweat smile";
    Smileys "🤣" "爆笑 笑い転げる" "rofl rolling laughing";
    Smileys "😂" "うれし泣き 爆笑 笑い泣き" "joy tears laughing";
    Smileys "🙂" "ほほえみ 微笑" "slightly smiling";
    Smileys "🙃" "逆さ 皮肉" "upside down";
    Smileys "😉" "ウインク" "wink";
    Smileys "😊" "照れ笑い にこにこ" "blush smiling";
    Smileys "😇" "天使 無邪気" "innocent angel halo";
    Smileys "🥰" "大好き ハート 愛" "smiling hearts love";
    Smileys "😍" "目がハート 好き" "heart eyes love";
    Smileys "🤩" "キラキラ 興奮 スター" "star struck excited";
    Smileys "😘" "投げキッス キス" "kissing heart";
    Smileys "😋" "おいしい うまい" "yum delicious";
    Smileys "😛" "舌を出す べー" "tongue";
    Smileys "😜" "ウインク 舌 ふざけ" "winking tongue";
    Smileys "🤪" "変顔 ふざけ" "zany crazy";
    Smileys "🤑" "お金 金" "money mouth";
    Smileys "🤗" "ハグ 抱擁" "hug hugging";
    Smileys "🤭" "くすくす 口を押さえる" "hand over mouth giggle";
    Smileys "🤫" "しー 静かに 内緒" "shush quiet secret";
    Smileys "🤔" "考える うーん 思考" "thinking hmm";
    Smileys "🤐" "口チャック 秘密" "zipper mouth";
    Smileys "🤨" "疑い 眉" "raised eyebrow suspicious";
    Smileys "😐" "無表情 真顔" "neutral";
    Smileys "😑" "無表情 呆れ" "expressionless";
    Smileys "😶" "口なし 無言" "no mouth silent";
    Smileys "😏" "にやり ドヤ顔" "smirk";
    Smileys "😒" "不満 しらけ" "unamused";
    Smileys "🙄" "呆れ 目をそらす" "eye roll";
    Smileys "😬" "しかめ面 気まずい" "grimacing awkward";
    Smileys "😌" "安心 ほっと" "relieved";
    Smileys "😔" "しょんぼり 落ち込み" "pensive";
    Smileys "😪" "眠い ねむい" "sleepy";
    Smileys "😴" "睡眠 寝る zzz" "sleeping";
    Smileys "😷" "マスク 風邪 病気" "mask sick";
    Smileys "🤒" "熱 体温計 病気" "fever thermometer sick";
    Smileys "🤢" "吐き気 気持ち悪い" "nauseated sick";
    Smileys "🤮" "嘔吐 吐く" "vomit";
    Smileys "🥵" "暑い あつい 熱" "hot face";
    Smileys "🥶" "寒い さむい 凍える" "cold face freezing";
    Smileys "🥴" "ふらふら 酔っ払い" "woozy dizzy";
    Smileys "😵" "目が回る めまい" "dizzy face";
    Smileys "🤯" "衝撃 頭爆発" "exploding head mind blown";
    Smileys "🥳" "お祝い パーティー" "partying party celebrate";
    Smileys "😎" "サングラス かっこいい" "sunglasses cool";
    Smileys "🤓" "オタク メガネ" "nerd glasses";
    Smileys "🧐" "片眼鏡 調査" "monocle inspect";
    Smileys "😕" "困惑 わからない" "confused";
    Smileys "😟" "心配 不安" "worried";
    Smileys "😮" "驚き 口を開ける" "open mouth surprised";
    Smileys "😲" "びっくり 驚愕" "astonished";
    Smileys "😳" "赤面 恥ずかしい" "flushed embarrassed";
    Smileys "🥺" "お願い うるうる" "pleading puppy eyes";
    Smileys "😢" "涙 泣く かなしい" "cry sad tear";
    Smileys "😭" "号泣 大泣き" "sob crying loudly";
    Smileys "😱" "恐怖 叫び ムンク" "scream fear";
    Smileys "😖" "混乱 困る" "confounded";
    Smileys "😩" "疲れた うんざり" "weary tired";
    Smileys "😫" "疲労 へとへと" "tired exhausted";
    Smileys "🥱" "あくび 退屈" "yawn bored";
    Smileys "😤" "鼻息 勝ち誇り" "triumph huff";
    Smileys "😡" "激怒 怒り" "pouting angry rage";
    Smileys "😠" "怒る 怒り" "angry";
    Smileys "🤬" "罵る 激怒" "cursing swearing";
    Smileys "😈" "悪魔 いたずら" "smiling devil imp";
    Smileys "💀" "ドクロ 死んだ" "skull dead";
    Smileys "💩" "うんち" "poop";
    Smileys "🤡" "ピエロ" "clown";
    Smileys "👻" "おばけ 幽霊" "ghost";
    Smileys "👽" "宇宙人 エイリアン" "alien";
    Smileys "🤖" "ロボット" "robot";
    Smileys "😺" "ねこ 猫 笑顔" "smiling cat";
    Smileys "🙈" "見ざる 猿" "see no evil monkey";
    Smileys "🙉" "聞かざる 猿" "hear no evil monkey";
    Smileys "🙊" "言わざる 猿" "speak no evil monkey";
    People "👍" "いいね 了解 グッド 賛成" "thumbs up like ok good";
    People "👎" "よくない 反対" "thumbs down dislike bad";
    People "👌" "オーケー 大丈夫" "ok hand";
    People "✌️" "ピース 勝利" "victory peace";
    People "🤞" "幸運 祈る" "crossed fingers luck";
    People "🤟" "愛してる" "love you gesture";
    People "🤘" "ロック メロイック" "rock on horns";
    People "🤙" "電話して シャカ" "call me shaka";
    People "👈" "左 指さし" "point left";
    People "👉" "右 指さし" "point right";
    People "👆" "上 指さし" "point up";
    People "👇" "下 指さし" "point down";
    People "☝️" "人差し指 ひとつ" "index pointing up";
    People "✋" "手 ストップ" "raised hand stop";
    People "👋" "バイバイ 手を振る こんにちは" "wave hello bye";
    People "🖐️" "パー 手のひら" "hand fingers splayed";
    People "👏" "拍手 ぱちぱち" "clap applause";
    People "🙌" "万歳 ばんざい" "raising hands hooray";
    People "👐" "開いた手" "open hands";
    People "🤝" "握手 協力" "handshake deal";
    People "🙏" "お願い 感謝 合掌 ありがとう" "pray please thanks";
    People "✍️" "書く 執筆" "writing hand";
    People "💪" "筋肉 力こぶ 頑張る" "muscle strong flex";
    People "👀" "目 見る" "eyes look";
    People "🧠" "脳 頭脳" "brain";
    People "👶" "赤ちゃん" "baby";
    People "🙋" "挙手 はい" "raising hand";
    People "🙇" "お辞儀 謝罪 土下座" "bow sorry";
    People "🤷" "肩をすくめる わからない" "shrug";
    People "🤦" "顔を覆う あちゃー" "facepalm";
    People "🙆" "オーケー まる" "gesture ok";
    People "🙅" "ダメ ばつ" "gesture no";
    People "💁" "案内 情報" "tipping hand information";
    People "🏃" "走る ランニング" "running runner";
    People "🚶" "歩く 散歩" "walking";
    People "💃" "ダンス 踊る" "dancer dancing";
    People "👨‍💻" "エンジニア プログラマー 開発者" "technologist developer coder";
    Animals "🐶" "犬 いぬ" "dog puppy";
    Animals "🐱" "猫 ねこ" "cat kitten";
    Animals "🐭" "ねずみ" "mouse";
    Animals "🐹" "ハムスター" "hamster";
    Animals "🐰" "うさぎ" "rabbit bunny";
    Animals "🦊" "きつね" "fox";
    Animals "🐻" "くま 熊" "bear";
    Animals "🐼" "パンダ" "panda";
    Animals "🐨" "コアラ" "koala";
    Animals "🐯" "とら 虎" "tiger";
    Animals "🦁" "ライオン" "lion";
    Animals "🐮" "うし 牛" "cow";
    Animals "🐷" "ぶた 豚" "pig";
    Animals "🐸" "かえる" "frog";
    Animals "🐵" "さる 猿" "monkey";
    Animals "🐔" "にわとり" "chicken";
    Animals "🐧" "ペンギン" "penguin";
    Animals "🐦" "とり 鳥" "bird";
    Animals "🦆" "あひる かも" "duck";
    Animals "🦉" "ふくろう" "owl";
    Animals "🐝" "はち 蜂" "bee honeybee";
    Animals "🦋" "ちょう 蝶" "butterfly";
    Animals "🐢" "かめ 亀" "turtle";
    Animals "🐍" "へび 蛇" "snake";
    Animals "🐙" "たこ" "octopus";
    Animals "🐟" "さかな 魚" "fish";
    Animals "🐬" "イルカ" "dolphin";
    Animals "🐳" "くじら 鯨" "whale";
    Animals "🦀" "かに 蟹 ラスト" "crab rust ferris";
    Animals "🐛" "虫 バグ" "bug caterpillar";
    Animals "🌸" "桜 さくら 花" "cherry blossom sakura";
    Animals "🌹" "バラ 薔薇" "rose";
    Animals "🌻" "ひまわり" "sunflower";
    Animals "🌷" "チューリップ" "tulip";
    Animals "🍀" "四つ葉 クローバー 幸運" "four leaf clover luck";
    Animals "🌲" "木 常緑樹" "evergreen tree";
    Animals "🌵" "サボテン" "cactus";
    Animals "🍁" "もみじ 紅葉" "maple leaf autumn";
    Animals "🌙" "月 三日月 夜" "moon crescent night";
    Animals "☀️" "太陽 晴れ" "sun sunny";
    Animals "⛅" "曇り 晴れ時々曇り" "cloudy";
    Animals "🌧️" "雨" "rain";
    Animals "⛄" "雪だるま 雪" "snowman snow";
    Animals "🌈" "虹" "rainbow";
    Animals "⚡" "雷 稲妻 高速" "lightning zap fast";
    Animals "🔥" "炎 火 炎上 熱い" "fire hot lit";
    Animals "💧" "しずく 水" "droplet water";
    Animals "🌊" "波 海" "wave ocean";
    Food "🍎" "りんご" "apple";
    Food "🍊" "みかん オレンジ" "orange tangerine";
    Food "🍋" "レモン" "lemon";
    Food "🍌" "バナナ" "banana";
    Food "🍉" "すいか" "watermelon";
    Food "🍇" "ぶどう" "grapes";
    Food "🍓" "いちご" "strawberry";
    Food "🍑" "もも 桃" "peach";
    Food "🍒" "さくらんぼ" "cherries";
    Food "🥑" "アボカド" "avocado";
    Food "🍅" "トマト" "tomato";
    Food "🍆" "なす" "eggplant";
    Food "🍞" "パン 食パン" "bread";
    Food "🍔" "ハンバーガー" "hamburger burger";
    Food "🍟" "ポテト フライドポテト" "fries";
    Food "🍕" "ピザ" "pizza";
    Food "🍣" "寿司 すし" "sushi";
    Food "🍙" "おにぎり" "rice ball onigiri";
    Food "🍚" "ご飯 ごはん" "rice";
    Food "🍜" "ラーメン 麺" "ramen noodles";
    Food "🍛" "カレー" "curry";
    Food "🍱" "弁当" "bento";
    Food "🍤" "天ぷら えび" "tempura shrimp";
    Food "🍡" "団子 だんご" "dango";
    Food "🍦" "ソフトクリーム アイス" "ice cream";
    Food "🍰" "ケーキ ショートケーキ" "cake shortcake";
    Food "🎂" "誕生日ケーキ" "birthday cake";
    Food "🍫" "チョコレート" "chocolate";
    Food "🍩" "ドーナツ" "doughnut donut";
    Food "🍪" "クッキー" "cookie";
    Food "☕" "コーヒー ホット" "coffee hot beverage";
    Food "🍵" "お茶 緑茶" "tea green";
    Food "🍺" "ビール 乾杯" "beer";
    Food "🍻" "乾杯 ビール" "cheers beers";
    Food "🍷" "ワイン" "wine";
    Food "🥂" "乾杯 シャンパン" "clinking glasses toast";
    Food "🍶" "日本酒 酒" "sake";
    Travel "🚗" "車 自動車" "car automobile";
    Travel "🚕" "タクシー" "taxi";
    Travel "🚌" "バス" "bus";
    Travel "🚃" "電車" "train railway";
    Travel "🚄" "新幹線" "shinkansen bullet train";
    Travel "✈️" "飛行機" "airplane flight";
    Travel "🚀" "ロケット リリース 打ち上げ" "rocket launch ship";
    Travel "🚲" "自転車" "bicycle bike";
    Travel "🏠" "家 ホーム" "house home";
    Travel "🏢" "ビル 会社 オフィス" "office building";
    Travel "🏫" "学校" "school";
    Travel "🏥" "病院" "hospital";
    Travel "🗼" "東京タワー タワー" "tokyo tower";
    Travel "🗻" "富士山 山" "mount fuji";
    Travel "⛩️" "神社 鳥居" "shinto shrine torii";
    Travel "🏯" "城 お城" "japanese castle";
    Travel "🌏" "地球 世界" "globe earth world";
    Travel "🗾" "日本地図 日本" "map of japan";
    Activities "🎉" "クラッカー お祝い おめでとう" "tada party popper celebrate";
    Activities "🎊" "くす玉 お祝い" "confetti ball";
    Activities "🎁" "プレゼント ギフト" "gift present";
    Activities "🎄" "クリスマス ツリー" "christmas tree";
    Activities "🎍" "門松 正月" "kadomatsu new year";
    Activities "🎏" "こいのぼり" "carp streamer";
    Activities "🎆" "花火" "fireworks";
    Activities "🎃" "ハロウィン かぼちゃ" "jack o lantern halloween";
    Activities "⚽" "サッカー" "soccer football";
    Activities "⚾" "野球" "baseball";
    Activities "🏀" "バスケ バスケットボール" "basketball";
    Activities "🎾" "テニス" "tennis";
    Activities "🏆" "トロフィー 優勝" "trophy winner";
    Activities "🥇" "金メダル 1位" "gold medal first";
    Activities "🎮" "ゲーム" "video game controller";
    Activities "🎯" "的 目標 ダーツ" "target bullseye dart";
    Activities "🎵" "音符 音楽" "musical note music";
    Activities "🎤" "マイク カラオケ" "microphone karaoke";
    Activities "🎨" "絵 パレット アート" "art palette";
    Activities "🎬" "映画 カチンコ" "movie clapper";
    Objects "📱" "スマホ 携帯" "mobile phone smartphone";
    Objects "💻" "パソコン ノート" "laptop computer";
    Objects "🖥️" "デスクトップ モニタ" "desktop computer monitor";
    Objects "⌨️" "キーボード" "keyboard";
    Objects "🖱️" "マウス" "computer mouse";
    Objects "💾" "保存 フロッピー" "floppy disk save";
    Objects "📷" "カメラ 写真" "camera photo";
    Objects "📺" "テレビ" "television tv";
    Objects "🔋" "電池 バッテリー" "battery";
    Objects "🔌" "プラグ 電源" "plug";
    Objects "💡" "電球 アイデア ひらめき" "bulb idea";
    Objects "🔦" "懐中電灯" "flashlight";
    Objects "📚" "本 書籍 勉強" "books study";
    Objects "📖" "読書 本" "open book read";
    Objects "📝" "メモ 書く" "memo note";
    Objects "✏️" "鉛筆 編集" "pencil edit";
    Objects "📌" "ピン 固定" "pushpin pin";
    Objects "📎" "クリップ 添付" "paperclip attachment";
    Objects "📋" "クリップボード" "clipboard";
    Objects "📅" "カレンダー 予定" "calendar date";
    Objects "📈" "グラフ 上昇" "chart increasing";
    Objects "📉" "グラフ 下降" "chart decreasing";
    Objects "📊" "棒グラフ 統計" "bar chart";
    Objects "📦" "箱 荷物 パッケージ" "package box";
    Objects "✉️" "封筒 メール" "envelope email";
    Objects "📧" "メール 電子メール" "e-mail email";
    Objects "🔒" "鍵 ロック" "lock locked";
    Objects "🔓" "解錠 アンロック" "unlock unlocked";
    Objects "🔑" "鍵 キー パスワード" "key password";
    Objects "🔧" "レンチ 修理 設定" "wrench fix";
    Objects "🔨" "ハンマー" "hammer";
    Objects "⚙️" "歯車 設定" "gear settings";
    Objects "🧪" "試験管 テスト 実験" "test tube experiment";
    Objects "🔍" "検索 虫眼鏡" "search magnifying glass";
    Objects "⏰" "目覚まし時計 アラーム" "alarm clock";
    Objects "⌛" "砂時計 待ち" "hourglass wait";
    Objects "💰" "お金 金袋" "money bag";
    Objects "💳" "クレジットカード" "credit card";
    Objects "🗑️" "ゴミ箱 削除" "wastebasket trash delete";
    Objects "🔔" "ベル 通知" "bell notification";
    Objects "📣" "メガホン 告知" "megaphone announcement";
    Objects "💊" "薬 錠剤" "pill medicine";
    EmojiSymbols "❤️" "ハート 赤 愛 好き" "red heart love";
    EmojiSymbols "🧡" "オレンジ ハート" "orange heart";
    EmojiSymbols "💛" "黄色 ハート" "yellow heart";
    EmojiSymbols "💚" "緑 ハート" "green heart";
    EmojiSymbols "💙" "青 ハート" "blue heart";
    EmojiSymbols "💜" "紫 ハート" "purple heart";
    EmojiSymbols "🖤" "黒 ハート" "black heart";
    EmojiSymbols "🤍" "白 ハート" "white heart";
    EmojiSymbols "💔" "失恋 割れたハート" "broken heart";
    EmojiSymbols "💕" "ふたつのハート ラブラブ" "two hearts";
    EmojiSymbols "💖" "キラキラハート" "sparkling heart";
    EmojiSymbols "✨" "キラキラ 輝き 新機能" "sparkles shiny new";
    EmojiSymbols "⭐" "星 スター" "star";
    EmojiSymbols "🌟" "輝く星" "glowing star";
    EmojiSymbols "💯" "100点 満点" "hundred points perfect";
    EmojiSymbols "💢" "怒りマーク" "anger symbol";
    EmojiSymbols "💥" "衝突 ドカン" "collision boom";
    EmojiSymbols "💤" "睡眠 zzz" "zzz sleeping";
    EmojiSymbols "💬" "吹き出し コメント" "speech balloon comment";
    EmojiSymbols "💭" "考え 吹き出し" "thought balloon";
    EmojiSymbols "✅" "チェック 完了 済み" "check mark done";
    EmojiSymbols "☑️" "チェックボックス" "check box";
    EmojiSymbols "✔️" "チェック 正解" "check";
    EmojiSymbols "❌" "バツ 誤り 失敗" "cross mark wrong";
    EmojiSymbols "⭕" "まる 正解" "hollow red circle";
    EmojiSymbols "❗" "びっくり 注意" "exclamation";
    EmojiSymbols "❓" "はてな 質問" "question";
    EmojiSymbols "⚠️" "警告 注意" "warning caution";
    EmojiSymbols "🚫" "禁止" "prohibited forbidden";
    EmojiSymbols "⛔" "進入禁止" "no entry";
    EmojiSymbols "♻️" "リサイクル" "recycle";
    EmojiSymbols "🆕" "新しい ニュー" "new button";
    EmojiSymbols "🆗" "オーケー" "ok button";
    EmojiSymbols "🆙" "アップ" "up button";
    EmojiSymbols "🔴" "赤丸" "red circle";
    EmojiSymbols "🟢" "緑丸" "green circle";
    EmojiSymbols "🔵" "青丸" "blue circle";
    EmojiSymbols "🟡" "黄丸" "yellow circle";
    EmojiSymbols "➕" "プラス 足す" "plus";
    EmojiSymbols "➖" "マイナス 引く" "minus";
    EmojiSymbols "🔗" "リンク" "link";
    EmojiSymbols "🈁" "ここ" "japanese here button";
    EmojiSymbols "🉐" "得" "japanese bargain";
    EmojiSymbols "㊗️" "祝" "japanese congratulations";
    EmojiSymbols "🈲" "禁" "japanese prohibited";
    Flags "🇯🇵" "日本 国旗" "japan flag jp";
    Flags "🇺🇸" "アメリカ 国旗" "united states usa flag";
    Flags "🇬🇧" "イギリス 国旗" "united kingdom uk flag";
    Flags "🇫🇷" "フランス 国旗" "france flag";
    Flags "🇩🇪" "ドイツ 国旗" "germany flag";
    Flags "🇰🇷" "韓国 国旗" "south korea flag";
    Flags "🇨🇳" "中国 国旗" "china flag";
    Flags "🏁" "チェッカーフラグ ゴール" "checkered flag finish";
    Flags "🚩" "旗 フラグ" "triangular flag";
    Flags "🏳️‍🌈" "レインボーフラッグ" "rainbow flag pride";
};

pub static KAOMOJI: &[ExpressionEntry] = entries! {
    Happy "(*^▽^*)" "うれしい 笑顔 にこにこ" "happy smile";
    Happy "(^_^)" "にこにこ 笑顔" "smile";
    Happy "(*´▽`*)" "ほんわか しあわせ" "happy blissful";
    Happy "(≧▽≦)" "大喜び うれしい" "excited joy";
    Happy "ヽ(•‿•)ノ" "わーい 喜び" "yay cheer";
    Happy "(๑˃ᴗ˂)ﻭ" "やったー ガッツポーズ" "yay victory";
    Happy "٩(ˊᗜˋ*)و" "やった 元気" "yay cheerful";
    Happy "(o^^o)" "にっこり" "smile";
    Happy "(￣▽￣)" "にやにや" "grin smug";
    Happy "( ´ ▽ ` )ﾉ" "やあ 手を振る" "wave hi";
    Happy "(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧" "キラキラ わーい" "sparkle excited";
    Happy "ヽ(^o^)丿" "ばんざい" "banzai hooray";
    Happy "(*≧ω≦)" "うれしい ω" "happy cute";
    Happy "(✿◠‿◠)" "お花 ほほえみ" "flower smile";
    Happy "(・∀・)" "にやり いいね" "grin";
    Happy "( ˘ω˘ )" "まったり 満足" "content relaxed";
    Happy "(๑•̀ㅂ•́)و✧" "がんばる やる気" "determined fighting";
    Love "(♡´▽`♡)" "大好き ハート" "love hearts";
    Love "(*˘︶˘*).｡.:*♡" "しあわせ ハート" "love blissful";
    Love "(づ｡◕‿‿◕｡)づ" "ぎゅー ハグ" "hug";
    Love "(っ´▽`)っ" "ハグ だっこ" "hug";
    Love "(´ε｀ )♡" "キス ちゅー" "kiss";
    Love "(灬º‿º灬)♡" "照れ 好き" "blush love";
    Sad "(´・ω・`)" "しょぼーん しょんぼり" "sad disappointed";
    Sad "(;_;)" "泣く 涙" "cry tears";
    Sad "(T_T)" "泣く 涙" "cry tears";
    Sad "(ToT)" "号泣" "crying";
    Sad "(´；ω；`)" "ぶわっ 泣く" "sobbing";
    Sad "(｡•́︿•̀｡)" "しょんぼり かなしい" "sad pout";
    Sad "orz" "がっくり 落ち込み 挫折" "despair kneel";
    Sad "(-_-;)" "困った 汗" "troubled sweat";
    Sad "(´Д｀)" "はぁ うんざり" "sigh fed up";
    Sad "(._.)" "しゅん" "sad quiet";
    Angry "(#`Д´)" "怒り むかっ" "angry";
    Angry "(╬ Ò﹏Ó)" "激怒 怒り" "furious";
    Angry "(｀ε´)" "ぷんぷん 不満" "pout grumpy";
    Angry "(ノಠ益ಠ)ノ彡┻━┻" "ちゃぶ台返し 怒り" "table flip angry";
    Angry "(╯°□°）╯︵ ┻━┻" "ちゃぶ台返し" "table flip";
    Angry "┬─┬ノ( º _ ºノ)" "ちゃぶ台戻す" "put table back";
    Angry "(￣^￣)" "ふん 不機嫌" "hmph";
    Surprised "(゜o゜)" "びっくり 驚き" "surprised";
    Surprised "Σ(ﾟДﾟ)" "えっ 驚愕" "shocked";
    Surprised "(⊙_⊙)" "きょとん 驚き" "stare surprised";
    Surprised "w(ﾟoﾟ)w" "おどろき すごい" "wow";
    Surprised "(°ロ°)" "がーん 衝撃" "shock";
    Surprised "(・o・)" "おお" "oh";
    Surprised "(￣□￣;)" "ぎょっ 唖然" "dumbfounded";
    Greeting "(・ω・)ノ" "やあ こんにちは" "hello wave";
    Greeting "( ´ ∀ ` )ﾉ" "やあ 挨拶" "hi wave";
    Greeting "(^_^)/" "やあ おはよう" "hi";
    Greeting "(^^)/~~~" "バイバイ さようなら" "bye wave";
    Greeting "(*・ω・)ﾉ" "おはよう こんにちは" "hello";
    Greeting "(｀・ω・´)ゞ" "了解 敬礼 ラジャー" "salute roger";
    Greeting "m(_ _)m" "よろしく お願い お辞儀" "bow please";
    Apology "<(_ _)>" "すみません お辞儀" "bow sorry";
    Apology "(_ _)" "ぺこり お辞儀" "bow";
    Apology "m(__)m" "ごめんなさい 謝罪" "sorry apology";
    Apology "(>_<)" "しまった 失敗 くやしい" "oops frustrated";
    Apology "(^_^;)" "苦笑い 汗" "awkward sweat";
    Apology "(；´∀｀)" "あはは 苦笑い" "awkward laugh";
    Apology "(´・ω・`;)" "申し訳ない 困った" "sorry worried";
    Animal "(=^・^=)" "ねこ 猫" "cat";
    Animal "ฅ^•ﻌ•^ฅ" "ねこ 猫の手" "cat paws";
    Animal "U・ᴥ・U" "いぬ 犬" "dog";
    Animal "(・(ｪ)・)" "くま 熊" "bear";
    Animal "ʕ•ᴥ•ʔ" "くま 熊" "bear";
    Animal "(\\_/)\n( •_•)\n/ >🍪" "うさぎ クッキー" "bunny cookie";
    Animal "くコ:彡" "いか イカ" "squid";
    Action "_(:3」∠)_" "だらだら ぐったり" "lazy lying exhausted";
    Action "(っ˘ω˘ς )" "おやすみ 眠い" "sleepy goodnight";
    Action "( ˘ω˘)ｽﾔｧ" "すやすや 寝る" "sleeping";
    Action "┐(￣ヘ￣)┌" "やれやれ お手上げ" "shrug whatever";
    Action "¯\\_(ツ)_/¯" "しらんがな 肩をすくめる" "shrug";
    Action "( ・´ー・｀)" "ドヤ顔" "smug";
    Action "( ˙꒳˙ )" "ぽかん" "blank stare";
    Action "φ(..)メモメモ" "メモ 書く" "memo writing";
    Action "( ´-ω-)y-~" "一服 休憩" "break smoke";
    Action "(｡-_-｡)" "照れ もじもじ" "shy";
    Action "(`･ω･´)" "キリッ 真剣" "serious determined";
    Action "(ง •̀_•́)ง" "ファイト がんばる" "fight determined";
    Action "( ﾟ∀ﾟ)o彡゜" "えーりん わっしょい" "cheer chant";
    Action "(*ﾟーﾟ)ゞ" "てへ" "tehe";
    Action "(｀・ω・´)b" "グッド 了解" "good thumbs up";
};

pub static SYMBOLS: &[ExpressionEntry] = entries! {
    Arrows "→" "右 矢印 みぎ" "right arrow";
    Arrows "←" "左 矢印 ひだり" "left arrow";
    Arrows "↑" "上 矢印 うえ" "up arrow";
    Arrows "↓" "下 矢印 した" "down arrow";
    Arrows "↔" "左右 矢印" "left right arrow";
    Arrows "↕" "上下 矢印" "up down arrow";
    Arrows "↗" "右上 矢印" "north east arrow";
    Arrows "↘" "右下 矢印" "south east arrow";
    Arrows "↙" "左下 矢印" "south west arrow";
    Arrows "↖" "左上 矢印" "north west arrow";
    Arrows "⇒" "ならば 二重矢印 右" "implies double right arrow";
    Arrows "⇐" "二重矢印 左" "double left arrow";
    Arrows "⇔" "同値 二重矢印" "iff double arrow equivalent";
    Arrows "↩" "戻る 矢印" "return left hook arrow";
    Arrows "↪" "進む 矢印" "right hook arrow";
    Arrows "⟶" "長い 矢印" "long right arrow";
    Arrows "➜" "太い 矢印" "heavy arrow";
    Arrows "▶" "再生 三角 右" "play triangle right";
    Arrows "◀" "三角 左" "triangle left";
    Arrows "▲" "三角 上" "triangle up";
    Arrows "▼" "三角 下" "triangle down";
    Math "±" "プラスマイナス" "plus minus";
    Math "×" "かける 掛け算" "multiply times";
    Math "÷" "割る 割り算" "divide division";
    Math "≠" "等しくない ノットイコール" "not equal";
    Math "≈" "ほぼ等しい 約" "approximately";
    Math "≒" "ほぼ等しい ニアリーイコール" "nearly equal";
    Math "≡" "合同 恒等" "identical congruent";
    Math "≤" "以下 小なりイコール" "less than or equal";
    Math "≥" "以上 大なりイコール" "greater than or equal";
    Math "∞" "無限 むげん" "infinity";
    Math "√" "ルート 平方根" "square root";
    Math "∑" "シグマ 総和" "sum sigma";
    Math "∏" "パイ 総乗" "product pi";
    Math "∫" "インテグラル 積分" "integral";
    Math "∂" "偏微分 デル" "partial derivative";
    Math "∆" "デルタ 差分" "delta increment";
    Math "∇" "ナブラ" "nabla gradient";
    Math "∈" "属する 要素" "element of";
    Math "∉" "属さない" "not element of";
    Math "⊂" "部分集合" "subset";
    Math "⊃" "上位集合" "superset";
    Math "∪" "和集合 カップ" "union";
    Math "∩" "共通部分 キャップ" "intersection";
    Math "∅" "空集合" "empty set";
    Math "∀" "全称 すべての" "for all";
    Math "∃" "存在 ある" "exists";
    Math "¬" "否定 ノット" "not negation";
    Math "∧" "かつ 論理積" "and conjunction";
    Math "∨" "または 論理和" "or disjunction";
    Math "∴" "ゆえに" "therefore";
    Math "∵" "なぜなら" "because";
    Math "°" "度 温度" "degree";
    Math "π" "パイ 円周率" "pi";
    Math "µ" "マイクロ ミュー" "micro mu";
    Math "‰" "パーミル" "per mille";
    Math "²" "二乗 2乗" "squared superscript two";
    Math "³" "三乗 3乗" "cubed superscript three";
    Math "½" "二分の一 半分" "one half";
    Currency "¥" "円 えん 円記号" "yen";
    Currency "￥" "円 全角" "fullwidth yen";
    Currency "$" "ドル" "dollar";
    Currency "€" "ユーロ" "euro";
    Currency "£" "ポンド" "pound sterling";
    Currency "₩" "ウォン" "won";
    Currency "₹" "ルピー" "rupee";
    Currency "₿" "ビットコイン" "bitcoin";
    Currency "¢" "セント" "cent";
    JapanesePunctuation "、" "読点 てん" "comma ideographic";
    JapanesePunctuation "。" "句点 まる" "full stop ideographic period";
    JapanesePunctuation "・" "中黒 なかぐろ" "middle dot katakana";
    JapanesePunctuation "「」" "かぎかっこ 括弧" "corner brackets quote";
    JapanesePunctuation "『』" "二重かぎかっこ" "white corner brackets";
    JapanesePunctuation "【】" "隅付き括弧 すみつき" "lenticular brackets";
    JapanesePunctuation "〔〕" "亀甲括弧 きっこう" "tortoise shell brackets";
    JapanesePunctuation "（）" "丸括弧 全角" "fullwidth parentheses";
    JapanesePunctuation "〈〉" "山括弧" "angle brackets";
    JapanesePunctuation "《》" "二重山括弧" "double angle brackets";
    JapanesePunctuation "…" "三点リーダー てんてん" "ellipsis";
    JapanesePunctuation "‥" "二点リーダー" "two dot leader";
    JapanesePunctuation "〜" "波ダッシュ から" "wave dash tilde";
    JapanesePunctuation "ー" "長音 のばし" "prolonged sound mark";
    JapanesePunctuation "―" "ダッシュ 全角" "horizontal bar dash";
    JapanesePunctuation "※" "米印 こめじるし 注" "reference mark note";
    JapanesePunctuation "〒" "郵便 郵便番号" "postal mark";
    JapanesePunctuation "々" "繰り返し 同の字点" "iteration mark";
    JapanesePunctuation "〃" "同上 ノノ字点" "ditto mark";
    JapanesePunctuation "〆" "しめ 締め" "closing mark shime";
    JapanesePunctuation "♪" "音符 おんぷ" "eighth note music";
    JapanesePunctuation "☆" "白星 ほし" "white star";
    JapanesePunctuation "★" "黒星 ほし" "black star";
    JapanesePunctuation "○" "まる 白丸" "white circle";
    JapanesePunctuation "●" "黒丸" "black circle";
    JapanesePunctuation "◎" "二重丸" "bullseye double circle";
    JapanesePunctuation "◇" "ひし形 白" "white diamond";
    JapanesePunctuation "◆" "ひし形 黒" "black diamond";
    JapanesePunctuation "□" "四角 白" "white square";
    JapanesePunctuation "■" "四角 黒" "black square";
    JapanesePunctuation "△" "三角 白" "white triangle";
    Keys "⌘" "コマンド キー" "command cmd key mac";
    Keys "⌥" "オプション キー" "option alt key mac";
    Keys "⇧" "シフト キー" "shift key";
    Keys "⌃" "コントロール キー" "control ctrl key";
    Keys "⏎" "リターン エンター キー" "return enter key";
    Keys "↵" "改行 エンター" "enter carriage return";
    Keys "⌫" "バックスペース 削除 キー" "backspace delete key";
    Keys "⌦" "デリート 前方削除" "forward delete key";
    Keys "⇥" "タブ キー" "tab key";
    Keys "⇤" "バックタブ" "backtab key";
    Keys "⎋" "エスケープ キー" "escape esc key";
    Keys "⇪" "キャプスロック" "caps lock key";
    Keys "⏏" "イジェクト 取り出し" "eject key";
    Keys "⌤" "エンター テンキー" "enter key numeric";
    Keys "⇞" "ページアップ" "page up key";
    Keys "⇟" "ページダウン" "page down key";
    Keys "↖︎" "ホーム" "home key";
    Keys "⊞" "ウィンドウズ スーパー キー" "windows super key";
    Keys "␣" "スペース 空白" "space key";
    Misc "©" "著作権 コピーライト" "copyright";
    Misc "®" "登録商標" "registered";
    Misc "™" "商標 トレードマーク" "trademark";
    Misc "§" "セクション 節" "section";
    Misc "¶" "段落 パラグラフ" "pilcrow paragraph";
    Misc "†" "ダガー 短剣" "dagger";
    Misc "‡" "二重ダガー" "double dagger";
    Misc "•" "ビュレット 箇条書き" "bullet";
    Misc "‣" "三角ビュレット" "triangular bullet";
    Misc "♂" "男性 オス" "male";
    Misc "♀" "女性 メス" "female";
    Misc "℃" "摂氏 度" "celsius";
    Misc "№" "ナンバー 番号" "numero number";
    Misc "℡" "電話" "telephone sign";
    Misc "✓" "チェック" "check mark";
    Misc "✗" "バツ" "ballot x";
    Misc "♠" "スペード" "spade";
    Misc "♥" "ハート トランプ" "heart suit";
    Misc "♦" "ダイヤ" "diamond suit";
    Misc "♣" "クラブ" "club suit";
    Misc "☀" "晴れ 太陽" "sun";
    Misc "☁" "曇り 雲" "cloud";
    Misc "☂" "雨 傘" "umbrella";
    Misc "☎" "電話" "telephone";
    Misc "〓" "げた 下駄" "geta mark";
};

pub fn entries(kind: ExpressionKind) -> &'static [ExpressionEntry] {
    match kind {
        ExpressionKind::Emoji => EMOJI,
        ExpressionKind::Kaomoji => KAOMOJI,
        ExpressionKind::Symbol => SYMBOLS,
    }
}

const SCORE_VALUE_EXACT: u32 = 1000;
const SCORE_KEYWORD_EXACT: u32 = 300;
const SCORE_KEYWORD_PREFIX: u32 = 200;
const SCORE_KEYWORD_CONTAINS: u32 = 100;
const SCORE_CATEGORY: u32 = 30;

/// `term` は小文字化済みであること
fn score_words(words: &str, term: &str) -> u32 {
    let mut best = 0;
    for word in words.split(' ') {
        let score = if word == term {
            SCORE_KEYWORD_EXACT
        } else if word.starts_with(term) {
            SCORE_KEYWORD_PREFIX
        } else if word.contains(term) {
            SCORE_KEYWORD_CONTAINS
        } else {
            0
        };
        best = best.max(score);
        if best == SCORE_KEYWORD_EXACT {
            break;
        }
    }
    best
}

fn score_term(entry: &ExpressionEntry, term: &str) -> u32 {
    if entry.value == term {
        return SCORE_VALUE_EXACT;
    }
    let keyword = score_words(entry.ja, term).max(score_words(entry.en, term));
    if keyword > 0 {
        return keyword;
    }
    if entry.category.label_ja().contains(term) || entry.category.label_en().contains(term) {
        return SCORE_CATEGORY;
    }
    0
}

/// 項目のスコア。空白区切りの全ての語に一致しなければ 0
pub fn score(entry: &ExpressionEntry, lowered_query: &str) -> u32 {
    let mut total = 0;
    for term in lowered_query.split_whitespace() {
        let s = score_term(entry, term);
        if s == 0 {
            return 0;
        }
        total += s;
    }
    total
}

/// キーワード検索（大文字小文字無視、部分一致）
///
/// 空のクエリでは全件を元の順序で返し、それ以外はスコアの高い順（同点は元の順序）に並べる
pub fn search(entries: &'static [ExpressionEntry], query: &str) -> Vec<&'static ExpressionEntry> {
    let query = query.trim();
    if query.is_empty() {
        return entries.iter().collect();
    }
    let lowered = query.to_lowercase();
    let mut scored: Vec<(u32, &'static ExpressionEntry)> = entries
        .iter()
        .filter_map(|entry| {
            let s = score(entry, &lowered);
            (s > 0).then_some((s, entry))
        })
        .collect();
    // sort_by_key は安定ソートなので同点は元の並び（カテゴリ順）を保つ
    scored.sort_by_key(|&(s, _)| std::cmp::Reverse(s));
    scored.into_iter().map(|(_, entry)| entry).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn data_sets_meet_minimum_sizes() {
        assert!(EMOJI.len() >= 200, "emoji: {}", EMOJI.len());
        assert!(KAOMOJI.len() >= 60, "kaomoji: {}", KAOMOJI.len());
        assert!(SYMBOLS.len() >= 80, "symbols: {}", SYMBOLS.len());
    }

    #[test]
    fn values_are_unique_and_keywords_are_well_formed() {
        for set in [EMOJI, KAOMOJI, SYMBOLS] {
            let mut seen = HashSet::new();
            for entry in set {
                assert!(seen.insert(entry.value), "duplicate {}", entry.value);
                assert!(!entry.ja.trim().is_empty(), "{}", entry.value);
                assert!(!entry.en.trim().is_empty(), "{}", entry.value);
                assert_eq!(entry.en, entry.en.to_lowercase(), "{}", entry.value);
                assert!(!entry.ja.contains("  ") && !entry.en.contains("  "));
            }
        }
    }

    #[test]
    fn required_key_symbols_exist() {
        for key in ["⌘", "⌥", "⇧", "⌃", "⏎", "⌫", "⇥"] {
            assert!(SYMBOLS.iter().any(|e| e.value == key), "{key}");
        }
    }

    #[test]
    fn search_matches_japanese_and_english_keywords() {
        let ja = search(EMOJI, "ねこ");
        assert!(ja.iter().any(|e| e.value == "🐱"));
        let en = search(EMOJI, "CAT");
        assert!(en.iter().take(2).any(|e| e.value == "🐱"));
        assert!(en.iter().all(|e| score(e, "cat") > 0));
        assert!(search(EMOJI, "寿司").iter().any(|e| e.value == "🍣"));
        assert_eq!(search(SYMBOLS, "command")[0].value, "⌘");
        assert_eq!(search(KAOMOJI, "ちゃぶ台")[0].category, Category::Angry);
    }

    #[test]
    fn exact_keyword_ranks_above_partial_match() {
        let results = search(EMOJI, "heart");
        let pos = |v: &str| results.iter().position(|e| e.value == v).unwrap();
        // "heart" と完全一致するキーワードを持つ項目が、"hearts" のような前方一致より先に来る
        assert!(pos("❤️") < pos("💕"));
    }

    #[test]
    fn multiple_terms_are_combined_with_and() {
        let results = search(EMOJI, "heart blue");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].value, "💙");
        assert!(search(EMOJI, "heart zzzzzz").is_empty());
    }

    #[test]
    fn value_and_category_can_be_searched() {
        assert_eq!(search(SYMBOLS, "→")[0].value, "→");
        let currency = search(SYMBOLS, "通貨");
        assert!(currency.iter().all(|e| e.category == Category::Currency));
        assert!(!currency.is_empty());
    }

    #[test]
    fn empty_query_returns_everything_in_order() {
        let all = search(KAOMOJI, "  ");
        assert_eq!(all.len(), KAOMOJI.len());
        assert_eq!(all[0].value, KAOMOJI[0].value);
    }

    #[test]
    fn entries_maps_kinds() {
        assert_eq!(entries(ExpressionKind::Emoji).len(), EMOJI.len());
        assert_eq!(entries(ExpressionKind::Kaomoji).len(), KAOMOJI.len());
        assert_eq!(entries(ExpressionKind::Symbol).len(), SYMBOLS.len());
    }
}
