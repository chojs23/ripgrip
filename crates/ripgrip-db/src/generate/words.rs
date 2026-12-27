//! The words that made-up rows consist of.

use super::Random;

/// The words of one language, each list separated by `|`.
pub(super) struct Words {
    pub first_names: &'static str,
    pub last_names: &'static str,
    /// Between the two, and which one comes first.
    pub name: fn(&str, &str) -> String,
    pub phone: fn(&mut Random, bool) -> String,
    pub cities: &'static str,
    pub countries: &'static str,
    pub streets: &'static str,
    pub address: fn(&str, &str, u64) -> String,
    pub companies: &'static str,
    pub branches: &'static str,
    pub qualities: &'static str,
    pub things: &'static str,
    pub sentences: &'static str,
}

pub(super) static ENGLISH: Words = Words {
    first_names: "Olivia|Liam|Emma|Noah|Ava|Lucas|Mia|Ethan|Sofia|Mason|Isla|Leo|Chloe|Oscar|Grace|Henry|Lily|Jack|Zoe|\
                  Samuel|Nora|Daniel|Ella|Adam|Ruby|Felix|Alice|Hugo|Clara|Owen|Maya|Simon|Eva|Peter|Julia|Marco|Hana|\
                  Ivan|Laura|Karim",
    last_names: "Smith|Miller|Garcia|Brown|Wilson|Moore|Clark|Lopez|Young|King|Wright|Hill|Green|Baker|Adams|Nelson|\
                 Carter|Rossi|Turner|Parker|Evans|Collins|Stewart|Morris|Cook|Rogers|Reed|Bailey|Bell|Cooper|Ward|\
                 Novak|Gray|Watson|Brooks|Kelly|Price|Bennett|Wood|Fischer",
    name: |first, last| format!("{first} {last}"),
    // These are kept for films and books, so nobody has them.
    phone: |random, is_crowded| match is_crowded {
        false => format!("{}-555-01{:02}", 200 + random.below(800), random.below(100)),
        true => format!("{}-555-{:04}", 200 + random.below(800), random.below(10_000)),
    },
    cities: "London|New York|Paris|Berlin|Madrid|Rome|Toronto|Sydney|Dublin|Vienna|Lisbon|Oslo|Chicago|Boston|Seattle|\
             Tokyo|Seoul|Prague|Zurich|Denver",
    countries: "United States|United Kingdom|Germany|France|Spain|Italy|Canada|Australia|Ireland|Austria|Portugal|Norway|\
                Japan|South Korea|Switzerland",
    streets: "Maple Street|Oak Avenue|Park Road|Church Street|Mill Lane|Station Road|High Street|River Drive|Hill Street|\
              Garden Way|Lake Road|Bridge Street|Sunset Boulevard|King Street|Elm Court",
    address: |city, street, number| format!("{number} {street}, {city}"),
    companies: "Bluebird|Northwind|Silver Oak|Bright Path|Redwood|Clearwater|Summit|Evergreen|Golden Gate|Lighthouse|\
                Riverside|Stonebridge|Sunrise|Greenfield|Harbor",
    branches: " Trading| Foods| Systems| Labs| Logistics| Design| Media| Energy| Partners| Studio",
    qualities: "Blue|Small|Classic|Bright|Soft|Modern|Wooden|Light|Smart|Warm|Simple|Green|Round|Quiet|Fresh|Red|\
                Portable|Heavy|Slim|Vintage",
    things: "Lamp|Chair|Notebook|Backpack|Mug|Desk|Jacket|Bottle|Keyboard|Pillow|Bicycle|Clock|Camera|Blanket|Umbrella|\
             Basket|Speaker|Mirror|Shelf|Wallet",
    sentences: "Please call before delivery.|Everything arrived in good condition.|The customer asked for a smaller size.|\
                Will be checked again next week.|Sent to the support team.|Works as expected.|\
                The box was slightly damaged.|Paid in two parts.|Leave it at the front door.|Waiting for an answer.|\
                Changed on request of the customer.|This is the second reminder.|Very friendly service.|\
                The color looks different than in the picture.|Would order again.|Needs a new photo.",
};

pub(super) static KOREAN: Words = Words {
    first_names: "민준|서연|도윤|서윤|시우|지우|하준|하은|주원|수아|지호|지유|준서|채원|건우|다은|현우|예은|선우|은서|우진|수빈|\
                  연우|예린|정우|소율|승현|지민|태윤|유나|은우|나은|지훈|가은|재윤|하린|성민|윤서|동현|혜원",
    last_names: "김|이|박|최|정|강|조|윤|장|임|한|오|서|신|권|황|안|송|류|홍",
    name: |first, last| format!("{last}{first}"),
    // No mobile number goes on with a zero.
    phone: |random, _| format!("010-0{:03}-{:04}", random.below(1000), random.below(10_000)),
    cities: "서울특별시|부산광역시|대구광역시|인천광역시|광주광역시|대전광역시|울산광역시|수원시|성남시|고양시|용인시|창원시|청주시|전주시|\
             천안시|제주시|포항시|춘천시|강릉시|여수시",
    countries: "대한민국|미국|일본|독일|프랑스|영국|이탈리아|스페인|캐나다|호주|베트남|태국|싱가포르|네덜란드|스위스",
    streets: "중앙로|시청로|역전로|공원로|문화로|평화로|산업로|학교길|은행나무길|강변로|벚꽃길|시장길|해안로|솔밭길|한마음로",
    address: |city, street, number| format!("{city} {street} {number}"),
    companies: "한빛|가온|미래|푸른|새롬|다온|누리|하늘|바른|늘봄|온누리|해솔|나래|참좋은|이음",
    branches: "상사|식품|전자|물산|소프트|디자인|물류|미디어|에너지|산업",
    qualities: "편안한|작은|튼튼한|가벼운|부드러운|깔끔한|따뜻한|밝은|간편한|파란|초록|둥근|조용한|신선한|빨간|휴대용|넉넉한|얇은|단단한|\
                고급",
    things: "의자|책상|조명|노트|가방|머그컵|재킷|물병|키보드|베개|자전거|시계|카메라|담요|우산|바구니|스피커|거울|선반|지갑",
    sentences: "배송 전에 전화 주세요.|좋은 상태로 잘 도착했습니다.|더 작은 사이즈를 요청하셨습니다.|다음 주에 다시 확인할 예정입니다.|\
                지원팀에 전달했습니다.|예상대로 잘 작동합니다.|상자가 조금 찌그러졌습니다.|두 번에 나누어 결제했습니다.|\
                문 앞에 놓아 주세요.|답변을 기다리고 있습니다.|고객 요청으로 변경했습니다.|두 번째 안내입니다.|매우 친절합니다.|\
                사진과 색이 조금 다릅니다.|다음에도 주문할게요.|새 사진이 필요합니다.",
};
