//! Rules that need the structure of a sentence: the noun in front of the verb, clauses joined by a comma, sentences
//! without a main clause, a change of tense (docs/re/40-tools-menu.md). A small list of our own tells the common verbs
//! and nouns with their forms. A subject or a clause counts only if every word of it is known, so a sentence
//! with other words passes in silence.

use super::{any, Finder, Paragraph, RuleClass as C, Sentence, Word};
use std::collections::HashMap;
use std::sync::OnceLock;

const BASE: u16 = 1;
/// Third person, `goes`.
const THIRD: u16 = 2;
const PAST: u16 = 4;
/// The form after `have`.
const DONE: u16 = 8;
const ONE: u16 = 16;
const MANY: u16 = 32;
const ADJECTIVE: u16 = 64;
/// Stands for one and has no form for many: `water`.
const MASS: u16 = 128;
/// A group of people or an amount: verbs of both forms go with it.
const GROUP: u16 = 256;
/// Any noun.
const NOUN: u16 = ONE | MANY | MASS | GROUP;

/// Plain form, past, form after `have`.
const IRREGULAR: &str = "begin began begun|bite bit bitten|blow blew blown|break broke broken|bring brought brought|build built built|\
buy bought bought|catch caught caught|choose chose chosen|come came come|cost cost cost|cut cut cut|draw drew drawn|\
drink drank drunk|drive drove driven|eat ate eaten|fall fell fallen|feed fed fed|feel felt felt|fight fought fought|find found found|\
fly flew flown|forget forgot forgotten|forgive forgave forgiven|get got got|give gave given|go went gone|grow grew grown|hear heard heard|\
hide hid hidden|hit hit hit|hold held held|hurt hurt hurt|keep kept kept|know knew known|lead led led|leave left left|lend lent lent|\
let let let|lose lost lost|make made made|mean meant meant|meet met met|pay paid paid|put put put|read read read|ride rode ridden|\
ring rang rung|rise rose risen|run ran run|say said said|see saw seen|seek sought sought|sell sold sold|send sent sent|set set set|\
shake shook shaken|shoot shot shot|shut shut shut|sing sang sung|sit sat sat|sleep slept slept|speak spoke spoken|spend spent spent|\
stand stood stood|steal stole stolen|swim swam swum|take took taken|teach taught taught|tell told told|think thought thought|\
throw threw thrown|understand understood understood|wake woke woken|wear wore worn|win won won|write wrote written";

const REGULAR: &str = "access decrease benefit impact influence focus act add address amount concern matter result arrange arrest attend bake bark behave breathe build burn cancel cause celebrate change chase cheat cheer compete confirm \
confuse connect consist continue control convince correct cough count cover crash cross damage dare delay design doubt drag drown dry \
elect encourage end escape estimate exercise expand fear fetch file fold freeze frighten glance greet guard guess guide handle heat \
hire hunt hurry ignore impress inherit injure inspect install intend interrupt investigate iron kiss lack last launch lift lock look lower \
mail march mark match measure melt mix nod note obey object order own pack park pass pause perform phone place plan plant please point post \
practice practise pray press pretend print raise reject relax rent rescue rest ride roll rub ruin sail satisfy search separate settle shock \
shop sign slip sneeze sort sound speed spell spill stare state step study succeed surprise surround swallow switch taste teach tease \
test tie tire train trust type vanish waste weigh whisper whistle wipe wrap yawn yell accept add admit agree allow answer appear arrive ask avoid believe belong borrow call carry clean climb close collect \
compare complain consider contain continue cook create cry dance decide deliver deny depend describe destroy develop die disagree \
disappear discover discuss earn employ enjoy enter examine exist expect explain fail finish fix follow gather grab happen hate help hope \
hurry identify imagine improve include increase indicate inform insist introduce invite join jump kick kill knock laugh learn like listen \
live look love manage marry mention miss move need notice obtain occur offer open paint pick play pour prefer prepare prevent produce \
promise protect prove provide pull push raise reach realize receive recognize recommend reduce refuse regret remain remember remove repair \
repeat replace reply require return rush save scream seem serve share shout show smile smoke solve start stay stop suffer suggest suppose \
talk thank touch trap travel try turn use visit vote wait walk want warn wash watch wish wonder work worry";

/// Things that can be counted. Collective nouns are left out: both forms of a verb go with them.
const NOUNS: &str = "control increase decrease concern use abuse access aid appeal approach attempt benefit call care claim contact copy cost cure cut delay display \
fall finding focus gain guess hit hunt impact influence lead move offer plan practice release rise run search shift start switch trust try turn walk accident activity advantage agency airport aim ambulance amount angle ankle ant appointment arrow article assistant attack \
author award balcony balloon band banana barn basket bathroom battery battle beach bean bear beard bedroom bee belt bench bill biscuit blanket \
block board bomb bone boss bowl brain branch bride broom brush bucket bull bullet burglar bush butcher butterfly button cabin cable cage \
calendar camel camp campaign canal candidate candle cap career carpet carrot castle cause ceiling cell century ceremony certificate chain \
challenge chance change character charge chef chest chicken circle clerk climber cloud clown clue coach coast coin collar colleague college color \
colour column comment community competition concert conference conclusion conversation copy cottage cough county cover crab crime criminal \
crowd cupboard curtain cushion danger dance deal death debt defect degree demand dentist department deposit desert design device diagram \
dictionary difference difficulty disaster discovery discussion disease district doll dollar donkey doorbell dragon drawer drawing drum duty \
eagle edge editor election elephant elevator emergency enemy envelope environment error essay estate evening exam examination excuse \
exhibition expert explanation face fan fault fear feather fee feeling fence ferry festival fight figure film firm flame flood flute fly folk \
football forest fork fountain fox frame fridge frog function funeral garage gardener gentleman ghost glove goat grade grandfather \
grandmother grape grave group guard guitar gun habit hall hammer handle harbor hat hen hero hill hole home hook hope hunter \
ice-cream illness image incident industry injury inn insect instruction instrument interview invention invitation investigation jacket jar jewel \
journey judge jury kid kind king kiss knee knife knot ladder lady language laptop lawn legend lemon level library license lid lie light limit line \
link lip liquid loan lock log look lorry loss mark market marriage match mayor meadow measure measurement mechanic medal melody memory menu \
merchant message metal minister mirror mission mistake mixture monkey monster monument motor motorcycle movement mug muscle museum \
musician nail neck necklace needle nest net network nose notebook notice novel number oak obstacle ocean onion opening operation opinion \
opportunity orchestra oven owl pain pair palace pan panel parcel parent park parrot passage passport path pattern peach pear peasant period \
phase photograph photographer phrase pianist pie pig pill pillow pilot pipe pirate plane planet plate platform plot pocket poet policeman \
policy politician pond pool port porter position post pot potato prayer presentation prince princess principle prison prisoner process \
promise pupil puppy purpose purse puzzle queen queue quiz rabbit race radio railway rat ray reader receipt recipe recommendation region \
relative religion repair reply representative requirement resource respect response rest result review reward ribbon rider rifle ring risk robot \
role roof rope rose route row rug ruler sail salad sale sandwich saw scene schedule scheme screen sculpture sea search season servant session \
setting shadow shape sheet shelf shock shoot shore shot show shower shutter side sight signal signature singer sink site situation size skill skirt \
slave sleeve slice snake sock sofa sort source space specialist speech speed spider spoon spot spring square stage stair stall stamp \
standard stand state statement statue steak stomach stool stop stove stranger strategy stream strike studio style sum summer sun sweater \
symbol symptom tailor tale talk tap tape target tax taxi team technique telephone television temple tent term territory theater theatre theme theory \
thief throat throne thumb tie tiger tip tire title toe tomato tongue tool tooth topic torch tourist towel tower track trader tractor tradition \
trap tray treatment trial triangle trick tunnel twin type umbrella uniform union unit university vacation valley van vase vegetable vehicle \
victim view villager violin visit vote voter voyage waiter waitress walk warning weapon wedding weekend whale wing winter wire wish \
witness wolf wound wrist yard zoo account address adult agreement airplane animal answer apartment apple area arm article artist aunt baby bag ball bank \
bed bell bicycle bird boat body book bottle box boy bridge brother building bus business cake camera captain car card cat chair chapter \
child church city claim client clock coat computer condition contract cook copy corner country course court cousin cow cup customer date \
daughter day decision desk detail dinner director dish doctor document dog door dream dress driver duck ear effect egg employee engine \
engineer error event example exercise eye fact factory farm farmer father feature field file finger fire fish flag flight floor flower \
folder foot form friend game garden gate gift girl glass goal guest guide hand hat head holiday home horse hospital hotel hour house \
husband idea island item job key kitchen lake lamp law lawyer leader leaf leg lesson letter lion list machine man manager map market \
matter meal meeting member message method mile minute mistake model moment month mother mountain mouse movie name neighbor neighbour \
newspaper night note nurse object office officer option orange order owner page painting paper parent part party passenger patient pen \
pencil person phone photo piano picture plan plant plate player poem point president price printer prize problem product professor \
program project proposal question reason record report request restaurant result river road rock room rule sailor school scientist \
season seat secretary section seller sentence servant service ship shirt shoe shop shoulder sign singer sister soldier solution son \
song sound star station step stone store storm story street student study subject suggestion suit supplier system table tail task \
teacher test text thing thought ticket tool town toy train tree trip truck uncle user valley version village visitor voice volunteer \
wall watch week wheel wife window winner woman word worker writer year";

const ADJECTIVES: &str = "able active angry annual bad beautiful best better big black blue brave brief bright broken brown busy careful \
cheap clean clear clever cold common complete correct current daily dark dead dear deep different difficult dirty dry early easy empty \
entire exact expensive famous fast fat final fine first foreign free fresh friendly full funny general good great green grey happy hard \
healthy heavy high honest hot huge hungry important interesting kind large last late lazy left legal little local lonely long loud low \
main major minor modern narrow national new next nice noisy old only open original other own perfect plain pleasant poor popular \
possible present pretty previous private proper public quick quiet rare ready real recent red responsible rich right round sad safe same \
second serious sharp short sick silly similar simple single slow small smart soft special specific strange strong stupid successful sweet \
tall tasty terrible thick thin third tired tiny total true typical ugly unhappy useful usual various warm weak wet white whole wide wild \
wise wonderful wrong yellow young";

const MASSES: &str = "advice air art beer blood bread butter cement cheese chocolate clothing coal coffee copper corn cotton courage damage dust education \
electricity energy equipment evidence experience fire flour food fruit fuel fun furniture gas glue gold grass hair happiness health heat help history \
homework honey ice information ink iron jewelry juice justice knowledge lightning love luck luggage machinery mail math meat medicine milk money mud \
music nature noise oil paint paper patience peace petrol poetry pollution poverty power progress rain research rice safety salt sand silence \
silver sleep smoke snow soap soil soup steel sugar tea time traffic transport travel trouble truth violence water weather wine wood wool work";
const GROUPS: &str = "army association audience board cabinet class club committee company congress council couple crew crowd data department \
faculty family gang government group half herd jury lot majority management media minority number orchestra pair parliament part percent police \
press public range rest series society staff team union variety youth";

/// Form of a noun for many, or of a verb for `he`.
fn with_s(word: &str) -> String {
    let odd = [("man", "men"), ("woman", "women"), ("child", "children"), ("foot", "feet"), ("mouse", "mice"), ("person", "people"),
        ("leaf", "leaves"), ("wife", "wives"), ("knife", "knives"), ("wolf", "wolves"), ("thief", "thieves"), ("shelf", "shelves"), ("half", "halves"), ("fish", "fish"),
        ("tooth", "teeth"), ("policeman", "policemen"), ("gentleman", "gentlemen"), ("hero", "heroes"), ("potato", "potatoes"), ("tomato", "tomatoes"), ("quiz", "quizzes"), ("go", "goes"), ("do", "does")];
    if let Some((_, many)) = odd.iter().find(|(one, _)| *one == word) {
        return (*many).to_string();
    }
    match word.strip_suffix('y') {
        Some(stem) if !stem.ends_with(['a', 'e', 'o', 'u']) => format!("{stem}ies"),
        _ if word.ends_with(['s', 'x', 'z']) || word.ends_with("ch") || word.ends_with("sh") => format!("{word}es"),
        _ => format!("{word}s"),
    }
}

fn with_ed(word: &str) -> String {
    match word.strip_suffix('y') {
        _ if matches!(word, "stop" | "grab" | "admit" | "occur" | "regret" | "prefer" | "drag" | "hug" | "nod" | "rub" | "shop" | "slip" | "trap" | "wrap" | "plan" | "control") => format!("{word}{}ed", &word[word.len() - 1..]),
        Some(stem) if !stem.ends_with(['a', 'e', 'o', 'u']) => format!("{stem}ied"),
        _ if word.ends_with('e') => format!("{word}d"),
        _ => format!("{word}ed"),
    }
}

struct Forms {
    kinds: HashMap<String, u16>,
    /// Plain form of every form of a verb.
    plain: HashMap<String, &'static str>,
    past: HashMap<&'static str, String>,
    done: HashMap<&'static str, String>,
}

fn forms() -> &'static Forms {
    static ALL: OnceLock<Forms> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut f = Forms { kinds: HashMap::new(), plain: HashMap::new(), past: HashMap::new(), done: HashMap::new() };
        let mut verb = |base: &'static str, past: String, done: String| {
            for (form, kind) in [(base.to_string(), BASE), (with_s(base), THIRD), (past.clone(), PAST), (done.clone(), DONE)] {
                *f.kinds.entry(form.clone()).or_default() |= kind;
                f.plain.entry(form).or_insert(base);
            }
            f.past.insert(base, past);
            f.done.insert(base, done);
        };
        for v in IRREGULAR.split('|') {
            let mut parts = v.split_whitespace();
            if let (Some(base), Some(past), Some(done)) = (parts.next(), parts.next(), parts.next()) {
                verb(base, past.into(), done.into());
            }
        }
        for v in REGULAR.split_whitespace() {
            verb(v, with_ed(v), with_ed(v));
        }
        for n in NOUNS.split_whitespace() {
            *f.kinds.entry(n.to_string()).or_default() |= ONE;
            *f.kinds.entry(with_s(n)).or_default() |= MANY;
        }
        for n in MASSES.split_whitespace() {
            *f.kinds.entry(n.to_string()).or_default() |= MASS;
        }
        // These are groups whatever else they are; their forms for many are ordinary.
        for n in GROUPS.split_whitespace() {
            let k = f.kinds.entry(n.to_string()).or_default();
            *k = *k & !(ONE | MASS) | GROUP;
            if !matches!(n, "data" | "media" | "police" | "series" | "percent") {
                *f.kinds.entry(with_s(n)).or_default() |= MANY;
            }
        }
        for a in ADJECTIVES.split_whitespace() {
            *f.kinds.entry(a.to_string()).or_default() |= ADJECTIVE;
        }
        f
    })
}

fn kind(word: &str) -> u16 {
    forms().kinds.get(word).copied().unwrap_or(0)
}

fn is(word: &str, what: u16) -> bool {
    kind(word) & what != 0
}

const ADVERBS: &[&str] = &[
    "always", "often", "never", "usually", "really", "sometimes", "rarely", "seldom", "probably", "certainly", "also", "still", "already", "just", "finally",
];
/// Helping verbs, all of which are the verb of a clause.
const HELPERS: &[&str] = &[
    "is", "are", "was", "were", "am", "has", "have", "had", "does", "do", "did", "can", "could", "will", "would", "should", "must", "may", "might", "shall",
    "isn't", "aren't", "wasn't", "weren't", "hasn't", "haven't", "hadn't", "doesn't", "don't", "didn't", "can't", "couldn't", "won't", "wouldn't", "shouldn't",
];
const SUBJECTS: &[&str] = &["i", "he", "she", "it", "we", "they", "you"];
/// Pronoun and verb in one word.
const SHORT: &[&str] = &["it's", "he's", "she's", "i'm", "we're", "they're", "you're", "i've", "we've", "they've", "you've", "i'll", "he'll", "she'll", "we'll", "they'll", "you'll", "it'll"];
/// Words that make a clause part of another one, or that ask.
const JOINERS: &[&str] = &[
    "if", "when", "because", "although", "though", "while", "after", "before", "as", "since", "once", "unless", "until", "whenever", "where", "wherever",
    "whether", "that", "which", "who", "whom", "whose", "what", "whatever", "why", "how", "than", "lest", "whereas", "whoever", "till", "like", "so", "either", "neither", "both",
];
/// Verbs of speaking and thinking: "It is late, he said".
const SAYING: &[&str] = &[
    "say", "says", "said", "think", "thinks", "thought", "know", "knows", "knew", "believe", "believes", "believed", "suppose", "guess", "hope", "hopes", "hoped", "mean",
    "tell", "tells", "told", "ask", "asks", "asked", "add", "adds", "added", "write", "wrote", "writes", "wonder", "wondered", "explain", "explains", "explained", "insist",
    "insisted", "see", "admit", "admitted", "agree", "agreed", "promise", "promised", "reply", "replied", "swear", "imagine", "understand", "suggest", "suggested", "feel", "felt", "notice", "noticed", "point", "turns", "remember", "take",
];
const PREPOSITIONS: &[&str] = &[
    "of", "in", "on", "at", "for", "with", "from", "about", "by", "under", "near", "behind", "among", "inside", "outside", "over", "above", "below", "beside", "across",
];
const OWNERS: &[&str] = &["the", "my", "your", "his", "her", "its", "our", "their", "no", "some", "any"];
const FOR_ONE: &[&str] = &["a", "an", "this", "that", "each", "every", "another"];
const FOR_MANY: &[&str] = &["these", "those", "many", "several", "few", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "twelve", "twenty", "hundred"];
/// Words after which a noun group is over, so that the noun in front was its last word.
const AFTER_NOUN: &[&str] = &[
    "the", "a", "an", "and", "or", "but", "to", "that", "which", "who", "because", "when", "if", "while", "where", "yesterday", "today", "tomorrow", "now", "here", "there", "i", "he", "she",
    "it", "we", "they", "you", "my", "your", "his", "her", "our", "their", "me", "him", "us", "them",
    "every", "each", "this", "these", "those", "very", "too", "again", "at", "in", "on", "with", "for", "from",
];

/// Verb forms for one and for many.
const PAIRS: &[(&str, &str)] = &[
    ("is", "are"), ("was", "were"), ("has", "have"), ("does", "do"), ("isn't", "aren't"), ("wasn't", "weren't"), ("hasn't", "haven't"), ("doesn't", "don't"),
];

/// The other form of a verb for a subject that is `many`, if `verb` does not go with it.
fn other_form(verb: &str, many: bool) -> Option<String> {
    for (one, more) in PAIRS {
        if verb == *(if many { one } else { more }) {
            return Some((if many { more } else { one }).to_string());
        }
    }
    let f = forms();
    let k = kind(verb);
    let base = *f.plain.get(verb)?;
    match many {
        true if k & THIRD != 0 => Some(base.into()),
        false if k & BASE != 0 && k & PAST == 0 => Some(with_s(base)),
        _ => None,
    }
}

/// A noun group that is known word by word.
struct Group {
    /// Place behind its last word.
    end: usize,
    /// Place of the noun that decides, and whether it stands for many.
    head: usize,
    many: bool,
    /// Whether the number is sure.
    sure: bool,
}

struct View<'a> {
    w: &'a [Word],
}

impl<'a> View<'a> {
    fn low(&self, i: usize) -> &'a str {
        self.w.get(i).map_or("", |x| &x.low[..])
    }

    /// Whether word `i` follows the one before with a space only.
    fn joined(&self, i: usize) -> bool {
        i > 0 && self.w.get(i).is_some_and(|x| !x.gap.is_empty() && x.gap.chars().all(|c| c == ' '))
    }

    /// Word `i` if it is a neighbour of the one before.
    fn next(&self, i: usize) -> &'a str {
        if self.joined(i) { self.low(i) } else { "" }
    }

    /// `the old man` from word `i` on.
    fn group(&self, i: usize) -> Option<Group> {
        let first = self.low(i);
        let number = match first {
            _ if any(first, OWNERS) => None,
            _ if any(first, FOR_ONE) => Some(false),
            _ if any(first, FOR_MANY) => Some(true),
            _ => return None,
        };
        let mut at = i + 1;
        while at < i + 5 {
            let (word, then) = (self.next(at), self.next(at + 1));
            let k = kind(word);
            if word == "one" && number == Some(false) && at == i + 1 && any(first, &["this", "that", "each", "another"]) {
                return Some(Group { end: at + 1, head: at, many: false, sure: true });
            }
            if k & NOUN != 0 {
                // "the kitchen table": the last noun decides. "the answer is" has a verb behind it.
                let k2 = kind(then);
                if k & (ONE | MASS) != 0 && k2 & NOUN != 0 && k2 & (BASE | THIRD) == 0 {
                    at += 1;
                    continue;
                }
                let many = k & MANY != 0;
                // "these fish", or a wrong number, which has a rule of its own.
                if k & ONE != 0 && many || number.is_some_and(|n| n != many) {
                    return None;
                }
                return Some(Group { end: at + 1, head: at, many, sure: k & GROUP == 0 });
            }
            if k & ADJECTIVE == 0 {
                return None;
            }
            at += 1;
        }
        None
    }

    /// A subject with what belongs to its noun: `the list of the items`.
    fn subject(&self, i: usize) -> Option<Group> {
        let mut g = self.group(i).or_else(|| {
            // "One of the boys", "each of them", "everyone in the room".
            let whole = any(self.low(i), &["everyone", "everybody", "someone", "somebody", "nobody", "anyone", "anybody", "everything", "something", "nothing"]);
            let part = any(self.low(i), &["one", "each"]) && self.next(i + 1) == "of";
            (whole || part).then_some(Group { end: i + 1, head: i, many: false, sure: true })
        })?;
        for _ in 0..3 {
            if !any(self.next(g.end), PREPOSITIONS) && self.next(g.end) != "to" {
                break;
            }
            let inner = match self.next(g.end + 1) {
                "them" | "us" | "it" | "him" | "me" | "you" => g.end + 2,
                word if self.joined(g.end + 1) => match self.group(g.end + 1) {
                    Some(inner) => inner.end,
                    None if kind(word) & (MANY | MASS) != 0 && kind(word) & (BASE | THIRD) == 0 => g.end + 2,
                    // "the trip to Rome": a name says nothing about the verb.
                    None if kind(word) == 0 && self.w[g.end + 1].text.starts_with(char::is_uppercase) => g.end + 2,
                    None => return None,
                },
                _ => return None,
            };
            g.end = inner;
        }
        Some(g)
    }

    /// The verb of a clause whose subject begins at `i`: place of the subject's end and of the verb.
    fn clause(&self, i: usize) -> Option<usize> {
        let word = self.low(i);
        if any(word, SHORT) {
            return Some(i);
        }
        let (end, many) = match any(word, SUBJECTS) {
            true => (i + 1, None),
            false => self.subject(i).map(|g| (g.end, Some(g.many)))?,
        };
        let verb = if any(self.next(end), ADVERBS) { end + 1 } else { end };
        let v = self.next(verb);
        let known = any(v, HELPERS) || is(v, PAST) || match many {
            None => is(v, BASE | THIRD),
            // "the cook books" is no clause: what follows must begin something new.
            Some(many) => is(v, if many { BASE } else { THIRD }) && (!is(v, NOUN) || any(self.next(verb + 1), AFTER_NOUN)),
        };
        known.then_some(verb)
    }
}

/// A word that is a verb form here or may be one: unknown words with such an end too.
fn may_be_verb(word: &str) -> bool {
    any(word, HELPERS) || any(word, SHORT) || is(word, PAST | THIRD | BASE | DONE) || word.contains('\'') || word.ends_with("ed")
        || (kind(word) == 0 && !any(word, super::ENGLISH) && !any(word, &["through", "into", "along", "around", "against", "between", "during", "towards", "toward", "very", "too", "me", "him", "us", "them"]) && !any(word, PREPOSITIONS) && !word.ends_with("ly") && !word.ends_with("ing"))
}

impl Finder<'_> {
    pub(super) fn structure(&mut self, p: &Paragraph, s: &Sentence) {
        let v = View { w: s.w };
        for i in 0..s.w.len() {
            let before = if v.joined(i) { v.low(i - 1) } else { "" };
            let opens = i == 0
                || s.w[i].gap.trim_end() == ","
                || s.w[i].gap.starts_with([';', ':'])
                || any(before, &["because", "but", "when", "while", "although", "since", "so", "whereas", "unless"]);
            if opens {
                self.subject_and_verb(p, s, &v, i, i == 0);
            }
            self.there(p, s, &v, i);
            self.who(p, s, &v, i);
            self.noun_group(p, s, &v, i, before);
            self.verb_forms(p, s, &v, i, before, opens);
        }
        let plain_end = s.end.trim_start_matches(['"', '”', ')']).starts_with(['.', '!']);
        let quoted = s.w.iter().any(|x| x.gap.contains(['"', '“', '”', '(', ')', '/'])) || s.end.contains(['"', '”', ')']);
        if plain_end && !quoted {
            self.two_clauses(p, s, &v);
            self.incomplete(p, s, &v);
            self.tense(p, s, &v);
        }
    }

    fn subject_and_verb(&mut self, p: &Paragraph, s: &Sentence, v: &View, i: usize, first: bool) {
        let word = v.low(i);
        if any(word, SUBJECTS) {
            if word == "i" && s.w[i].text != "I" {
                return;
            }
            let mut at = i + 1;
            if any(v.next(at), ADVERBS) {
                at += 1;
            } else if any(v.next(at), HELPERS) {
                return; // the rule about neighbours has looked at it
            }
            let verb = v.next(at);
            let many = !any(word, &["he", "she", "it"]);
            if word == "i" && any(verb, &["is", "are", "am", "was", "were"]) {
                return;
            }
            let Some(right) = other_form(verb, many) else { return };
            // "It follow" is a mistake, but a verb that can be a noun needs more: "So it work permits".
            let then = v.next(at + 1);
            let goes_on = at + 1 == s.w.len() || any(then, AFTER_NOUN) || any(then, PREPOSITIONS);
            if !any(verb, HELPERS) && is(verb, NOUN | ADJECTIVE) && (any(word, &["it", "you"]) || !goes_on) {
                return;
            }
            let message = format!("The subject \"{}\" goes with the verb \"{right}\".", s.w[i].text);
            self.report(p, s, C::SubjectVerbAgreement, at..at + 1, &[&right], &message);
            return;
        }
        // "A lot of people is".
        if any(word, &["a", "the"]) && any(v.next(i + 1), &["lot", "number", "couple"]) && word == "a" && v.next(i + 2) == "of" {
            let mut at = i + 3;
            at += usize::from(is(v.next(at), ADJECTIVE) || any(v.next(at), OWNERS));
            if is(v.next(at), MANY) {
                if let Some(right) = PAIRS.iter().find(|x| x.0 == v.next(at + 1)).map(|x| x.1) {
                    self.report(p, s, C::SubjectVerbAgreement, at + 1..at + 2, &[right], &format!("\"{}\" are many, so the verb is \"{right}\".", s.w[at].text));
                }
            }
            return;
        }
        let Some(g) = v.subject(i) else { return };
        let mut at = g.end;
        if any(v.next(at), ADVERBS) {
            at += 1;
        }
        let verb = v.next(at);
        let helper = any(verb, HELPERS);
        // "Each of these have", "the day were it not".
        if !first && any(v.low(i), FOR_ONE) && verb == "were" {
            return;
        }
        // "Ten miles is a long way".
        const UNITS: &[&str] = &["miles", "hours", "minutes", "weeks", "months", "years", "days", "feet", "dollars", "pounds", "degrees"];
        if !g.sure || any(word, FOR_MANY) && any(v.low(g.head), UNITS) {
            return;
        }
        // "Something like that", "the area need only", "anybody want to go?", the name of a command.
        if verb == "like" || verb == "need" && any(v.next(at + 1), &["only", "not"]) || s.w.get(at).is_some_and(|x| x.text.starts_with(char::is_uppercase))
            || !helper && any(word, &["someone", "somebody", "anyone", "anybody"])
        {
            return;
        }
        let Some(right) = other_form(verb, g.many) else { return };
        // "The water use from this depth", "one type of change that matters".
        if !helper && !g.many && is(verb, NOUN) && !any(v.next(at + 1), &["the", "a", "how"])
            && !(v.next(at + 1) == "that" && is(v.low(at - 1), MANY))
        {
            return;
        }
        if !helper {
            // A noun of the group could look like a verb: what follows must begin something new.
            let then = v.next(at + 1);
            let goes_on = is(then, NOUN | ADJECTIVE) && !is(then, BASE | THIRD) && !g.many || any(then, AFTER_NOUN) && !any(then, &["and", "or", "but", "which", "who"]) || any(then, PREPOSITIONS) || any(then, &["how", "what"]);
            if !goes_on || (g.end > g.head + 1 && is(verb, NOUN)) && !any(then, &["that", "the", "a", "how"]) {
                return;
            }
            // "The cook books the", "the answer needs the": with one noun and a noun-like verb nothing is sure.
            if is(verb, NOUN) && g.end == g.head + 1 {
                return;
            }
        }
        let what = if g.many { "many" } else { "one" };
        let message = format!("The subject is \"{}\", which stands for {what}, so the verb is \"{right}\".", s.w[g.head].text);
        self.report(p, s, C::SubjectVerbAgreement, at..at + 1, &[&right], &message);
    }

    /// "There is many reasons", "there are a reason".
    fn there(&mut self, p: &Paragraph, s: &Sentence, v: &View, i: usize) {
        if v.low(i) != "there" || (i > 0 && v.joined(i) && !any(v.low(i - 1), &["and", "but", "because", "that", "if", "when", "so", "think", "know"])) {
            return;
        }
        let verb = v.next(i + 1);
        let Some(number) = PAIRS.iter().find_map(|(one, more)| (verb == *one).then_some(false).or((verb == *more).then_some(true))) else { return };
        if !any(verb, &["is", "are", "was", "were", "isn't", "aren't", "wasn't", "weren't"]) {
            return;
        }
        let then = v.next(i + 2);
        let right = match number {
            false => {
                let many = any(then, &["many", "several", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "these", "those"]);
                // "There is two miles", "there is two-thirds": amounts.
                let counted = is(v.next(i + 3), MANY) && !any(v.next(i + 3), &["miles", "hours", "minutes", "weeks", "months", "years", "days", "feet"]);
                let named = v.group(i + 2).filter(|g| v.joined(i + 2) && g.sure && g.many && !any(v.next(g.end), &["and"]));
                (many && counted || named.is_some()).then_some(true)
            }
            true => v.group(i + 2).filter(|g| v.joined(i + 2) && g.sure && !g.many && any(then, &["a", "an", "another"]) && !any(v.next(g.end), &["and", "or"])
                && !s.w.get(g.end).is_some_and(|x| x.gap.contains(','))).map(|_| false),
        };
        let Some(many) = right else { return };
        let Some(right) = other_form(verb, many) else { return };
        let message = format!("What is there stands for {}, so the verb is \"{right}\".", if many { "many" } else { "one" });
        self.report(p, s, C::SubjectVerbAgreement, i + 1..i + 2, &[&right], &message);
    }

    /// "People who was", "a man who have".
    fn who(&mut self, p: &Paragraph, s: &Sentence, v: &View, i: usize) {
        if v.next(i + 1) != "who" || !any(v.next(i + 2), &["is", "was", "has", "are", "were", "have", "don't", "doesn't", "isn't", "aren't"]) {
            return;
        }
        let k = kind(v.low(i));
        let of = (1..=6).any(|n| i >= n && (any(v.low(i - n), PREPOSITIONS) || v.low(i - n) == "to"));
        let many = match k & (ONE | MANY) {
            MANY => true,
            ONE => false,
            _ if any(v.low(i), &["those"]) => true,
            _ => return,
        };
        const PERSONS: &[&str] = &[
            "man", "woman", "person", "child", "boy", "girl", "friend", "student", "teacher", "doctor", "nurse", "worker", "writer", "father", "mother",
            "brother", "sister", "son", "daughter", "neighbor", "neighbour", "customer", "soldier", "officer", "member", "manager", "driver", "farmer",
            "guest", "visitor", "patient", "lawyer", "parent", "player", "user", "artist", "actor", "employee", "leader", "scientist", "singer", "sailor",
        ];
        if k != 0 && !PERSONS.iter().any(|n| v.low(i) == *n || with_s(n) == v.low(i)) {
            return; // "a better approach who": the noun stands further in front
        }
        // "One of the men who is", "the mother of the boys who was".
        if of || i >= 2 && any(v.low(i - 2), &["and", "or"]) || i >= 3 && any(v.low(i - 3), &["and", "or"]) || (!many && v.next(i + 2) == "were") {
            return;
        }
        let Some(right) = other_form(v.next(i + 2), many) else { return };
        let message = format!("\"Who\" stands for \"{}\" here, so the verb is \"{right}\".", s.w[i].text);
        self.report(p, s, C::SubjectVerbAgreement, i + 2..i + 3, &[&right], &message);
    }

    /// "These book", "a books", "many problem".
    fn noun_group(&mut self, p: &Paragraph, s: &Sentence, v: &View, i: usize, before: &str) {
        let first = v.low(i);
        let many = any(first, FOR_MANY);
        if !many && !any(first, &["a", "an", "this", "each", "every", "another"]) {
            return;
        }
        // "Strain A mice", "two out of three rule", "a facts and circumstances approach".
        if s.w[i].text == "A" && i > 0 || before == "of" || any(v.next(i + 1), &["next", "last", "first"]) {
            return;
        }
        // "A few", "every two weeks", "twenty five", "chapter two".
        if any(before, &["a", "the", "every", "one", "no", "by"]) || any(before, FOR_MANY) || is(before, ONE) || any(first, &["hundred", "few"]) {
            return;
        }
        let at = if is(v.next(i + 1), ADJECTIVE) && !is(v.next(i + 1), ONE | MANY) { i + 2 } else { i + 1 };
        let noun = v.next(at);
        let k = kind(noun);
        let wrong = if many { k & ONE != 0 && k & MANY == 0 } else { k & MANY != 0 && k & ONE == 0 };
        if !wrong || is(noun, ADJECTIVE) || noun == "people" {
            return;
        }
        // Another noun may follow: "these book covers", "a parents meeting". Only an end or a small word tells.
        let then = v.next(at + 1);
        let over = at + 1 == s.w.len() || any(then, AFTER_NOUN) || any(then, PREPOSITIONS) || any(then, HELPERS);
        // "This means", "this claims that", "a stores A": a verb or a letter.
        if !over || is(noun, THIRD | BASE) || s.w.get(at + 1).is_some_and(|x| x.gap.contains(['/', '-', '\''])) || any(noun, &["second", "part", "course", "stage", "door", "cell"]) {
            return;
        }
        if any(then, &["and", "or", "a"]) {
            return; // "two man and dog teams", "two year a"
        }
        let right = match many {
            true => with_s(noun),
            false => NOUNS.split_whitespace().find(|n| with_s(n) == noun).unwrap_or(noun).to_string(),
        };
        let message = format!("After \"{}\" stands the word for {}, \"{right}\".", s.w[i].text, if many { "many" } else { "one" });
        self.report(p, s, C::NounPhrase, at..at + 1, &[&right], &message);
    }

    fn verb_forms(&mut self, p: &Paragraph, s: &Sentence, v: &View, i: usize, before: &str, opens: bool) {
        let f = forms();
        let word = v.low(i);
        let next = v.next(i + 1);
        let k = kind(next);
        let Some(base) = f.plain.get(next).copied() else { return };
        let noun = k & (ONE | MANY | ADJECTIVE) != 0;
        let after_subject = any(before, SUBJECTS) || is(before, ONE | MANY);
        if i > 0 && s.w[i].text.starts_with(char::is_uppercase) {
            return; // "Bill May got it"
        }
        // "He will goes", "they can went".
        if any(word, &["will", "can", "may", "might", "shall", "could", "would", "should", "must", "can't", "won't", "didn't", "doesn't", "don't", "couldn't", "wouldn't", "shouldn't"])
            && (after_subject || word.contains('\''))
            && k & (THIRD | PAST) != 0
            && k & BASE == 0
            // "Let him who can found the city": a verb of its own.
            && next != "found" && next != "felt"
            && !noun
        {
            let message = format!("After \"{word}\" the verb has its plain form, \"{base}\".");
            self.report(p, s, C::IncorrectVerbForm, i + 1..i + 2, &[base], &message);
            return;
        }
        if word == "not" && any(before, &["did", "does", "do", "can", "could", "will", "would", "should", "must"]) && k & PAST != 0 && k & BASE == 0 && !noun && i >= 2
            && (any(v.low(i - 2), SUBJECTS) || is(v.low(i - 2), NOUN))
        {
            self.report(p, s, C::IncorrectVerbForm, i + 1..i + 2, &[base], &format!("After \"{before} not\" the verb has its plain form, \"{base}\"."));
            return;
        }
        // "He has write it".
        const SURE: &[&str] = &["go", "write", "eat", "give", "see", "take", "know", "speak", "choose", "forget", "begin", "grow", "throw", "steal", "wear"];
        if any(word, &["has", "have", "had", "hasn't", "haven't", "hadn't"]) && any(next, SURE) && any(before, SUBJECTS)
            // "You have write access".
            && (i + 2 == s.w.len() || any(v.next(i + 2), AFTER_NOUN) || any(v.next(i + 2), FOR_MANY) || any(v.next(i + 2), PREPOSITIONS) || any(v.next(i + 2), OWNERS))
        {
            let done = &f.done[base];
            self.report(p, s, C::IncorrectVerbForm, i + 1..i + 2, &[done], &format!("After \"{word}\" stands \"{done}\", not \"{next}\"."));
            return;
        }
        // "She is go home".
        if opens && any(word, &["he", "she", "they", "we", "i"]) && any(next, &["is", "are", "am", "was", "were"]) {
            return;
        }
        if any(word, &["is", "are", "am", "was", "were"]) && any(before, &["he", "she", "they", "we", "i"]) && (i < 2 || !v.joined(i - 1))
            && (any(next, SURE) || any(next, &["work", "live", "play", "wait", "sleep"]) && any(v.next(i + 2), PREPOSITIONS))
        {
            let ing = match base {
                "begin" => "beginning".to_string(),
                "forget" => "forgetting".to_string(),
                "see" => "seeing".to_string(),
                _ => format!("{}ing", base.strip_suffix('e').unwrap_or(base)),
            };
            self.report(p, s, C::IncorrectVerbForm, i + 1..i + 2, &[&ing], &format!("After \"{word}\" stands \"{ing}\", not \"{next}\"."));
        }
    }

    /// Comma splices and long chains of clauses.
    fn two_clauses(&mut self, p: &Paragraph, s: &Sentence, v: &View) {
        let w = s.w;
        // Three times "and he": the sentence does not end.
        let chained = (1..w.len()).filter(|&i| any(v.low(i - 1), &["and", "but", "so", "then"]) && v.joined(i) && any(v.low(i), SUBJECTS) && v.clause(i).is_some()).count();
        if chained >= 3 && v.clause(0).is_some() {
            self.report(p, s, C::RunOnSentence, 0..w.len(), &[], &format!("This sentence joins {} clauses. End it earlier.", chained + 1));
            return;
        }
        // "It was late we went home", with words that no clause follows.
        if v.low(0) == "it" && any(v.next(1), &["is", "was", "got"]) {
            let at = 2 + usize::from(any(v.next(2), &["very", "too", "so", "really"]));
            if any(v.next(at), &["late", "cold", "hot", "dark", "early", "warm", "wet"]) && v.next(at - 1) != "so" && any(v.next(at + 1), SUBJECTS) && v.clause(at + 1).is_some() {
                let from = w[at].at.end;
                self.report_chars(p, C::CommaSplice, from..from + 1, vec!["; ".into()], "Two sentences meet here without a mark between them.", s);
                return;
            }
        }
        let Some(verb) = v.clause(0).filter(|_| any(v.low(0), SUBJECTS) || any(v.low(0), SHORT) || v.group(0).is_some()) else { return };
        let commas: Vec<usize> = (verb + 1..w.len()).filter(|&i| !v.joined(i)).collect();
        let Some(&at) = commas.first().filter(|&&i| w[i].gap.trim_end() == ",") else { return };
        let simple = |from: usize, to: usize| !(from..to).any(|i| any(v.low(i), JOINERS) || any(v.low(i), SAYING) || any(v.low(i), &["not", "no", "the-more", "more"]) && i < 2);
        if at < 3 || !simple(0, at) || (0..at).any(|i| v.low(i) == "but") {
            return;
        }
        // "It was late, however we went" and "It was late, however, we went".
        const LINKS: &[&str] = &["however", "therefore", "moreover", "consequently", "nevertheless", "furthermore", "otherwise"];
        if any(v.low(at), LINKS) {
            let start = at + 1;
            let gap = w.get(start).map_or("", |x| x.gap.trim_end());
            if matches!(gap, "" | ",") && v.clause(start).is_some() && !commas[1..].iter().any(|&c| c != start) {
                let link = &w[at].text;
                let from = w[at - 1].at.end;
                let message = format!("Two sentences meet here. \"{link}\" cannot join them with a comma alone; a semicolon or a full stop can.");
                self.report_chars(p, C::CommaSplice, from..w[at].at.end, vec![format!("; {link},")], &message, s);
            }
            return;
        }
        let at = at + usize::from(v.low(at) == "then" && v.joined(at + 1));
        if commas.len() != 1 || w.len() - at < 3 || !any(v.low(at), SUBJECTS) && v.group(at).is_none() && !any(v.low(at), SHORT) {
            return;
        }
        let Some(second) = v.clause(at) else { return };
        // "He came late, you know": such words comment on the sentence.
        if any(v.low(second), SAYING) || any(v.low(second + 1), SAYING) || (any(v.low(second), HELPERS) && second + 1 >= w.len()) {
            return;
        }
        // "You are late, aren't you", a list "the man was tall, the woman was small" is a splice too.
        let message = "A comma alone joins two sentences here. Use a semicolon, a word such as \"and\", or a full stop.";
        let from = w[commas[0] - 1].at.end;
        self.report_chars(p, C::CommaSplice, from..from + 1, vec![";".into()], message, s);
    }

    /// "Because it was raining." and "Running through the park with the dog."
    fn incomplete(&mut self, p: &Paragraph, s: &Sentence, v: &View) {
        let w = s.w;
        if !w[0].text.starts_with(char::is_uppercase) || !s.end.starts_with('.') || w.len() < 4 || w.iter().any(|x| x.gap.contains([',', ';', ':', '—', '–'])) || w.iter().skip(1).any(|x| x.gap.contains('-')) {
            return;
        }
        let first = v.low(0);
        let n = w.len();
        if any(first, &["because", "although", "since", "unless", "though", "whereas", "if", "when", "while", "until"]) {
            // One clause behind the word and nothing else that can be a verb of the main clause.
            let Some(verb) = v.clause(1) else { return };
            let helper = any(v.low(verb), HELPERS);
            let rest: Vec<usize> = (verb + 1..n).collect();
            let other = rest.iter().any(|&i| {
                let word = v.low(i);
                let part_of_verb = helper && (i == verb + 1 || i == verb + 2 && any(v.low(verb + 1), ADVERBS) || i == verb + 2 && v.low(verb + 1) == "not");
                let after_to = any(v.low(i - 1), &["to", "the", "a", "an", "my", "his", "her", "our", "their", "your", "this", "that"]);
                !part_of_verb && !after_to && (any(word, SUBJECTS) || any(word, SHORT) || may_be_verb(word))
            });
            if !other {
                let message = format!("This is only a part of a sentence. \"{}\" needs another clause to lean on.", w[0].text);
                self.report(p, s, C::IncompleteSentence, 0..n, &[], &message);
            }
            return;
        }
        // "Which was the best day of my life."
        if first == "which" && any(v.next(1), &["is", "was", "means", "meant", "made", "makes"]) && !any(v.next(2), &["of", "one"]) {
            let other = (2..n).any(|i| any(v.low(i), HELPERS) || any(v.low(i), SUBJECTS) || any(v.low(i), SHORT));
            if !other {
                self.report(p, s, C::IncompleteSentence, 0..n, &[], "\"Which\" begins a part of the sentence before. Join the two.");
            }
            return;
        }
        // "After the long meeting with the new director."
        if any(first, &["after", "before", "during", "without"]) && v.joined(1) && v.group(1).is_some() {
            if !(1..n).any(|i| may_be_verb(v.low(i)) && !is(v.low(i), NOUN)) && n >= 6 {
                self.report(p, s, C::IncompleteSentence, 0..n, &[], "This sentence has no main verb.");
            }
            return;
        }
        if first.ends_with("ing") && first.len() > 5 && !any(first, &["during", "according", "nothing", "anything", "everything", "something", "morning", "evening", "concerning", "regarding", "following"])
            && any(v.next(1), &["the", "a", "my", "his", "her", "through", "in", "into", "along", "with", "over", "across", "at", "around", "for", "to", "on"])
        {
            if !(1..n).any(|i| may_be_verb(v.low(i)) && !is(v.low(i), NOUN)) {
                self.report(p, s, C::IncompleteSentence, 0..n, &[], "This sentence has no main verb. Say who does it.");
            }
            return;
        }
        // "The man in the garden with the dog."
        if v.subject(0).is_some_and(|g| g.end > g.head + 1 && n >= 6 && !is(v.low(g.end), BASE | THIRD | PAST)) {
            if !(1..n).any(|i| may_be_verb(v.low(i)) && !is(v.low(i), NOUN)) {
                self.report(p, s, C::IncompleteSentence, 0..n, &[], "This sentence has no verb.");
            }
        }
    }

    /// "Yesterday he goes to the shop", "she opens the door and walked in".
    fn tense(&mut self, p: &Paragraph, s: &Sentence, v: &View) {
        let f = forms();
        let w = s.w;
        // Before comes a time that is over.
        let start = match v.low(0) {
            "yesterday" => Some(1),
            "last" if any(v.next(1), &["night", "week", "month", "year", "summer", "winter", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"]) => Some(2),
            // "In 1995 she writes".
            "in" if v.next(1).len() == 4 && v.next(1).parse::<u32>().is_ok_and(|y| (1000..2010).contains(&y)) => Some(2),
            _ => None,
        };
        let here = |i: usize| w.get(i).is_some_and(|x| matches!(x.gap.trim_end(), "" | ","));
        let over = (1..w.len()).any(|i| v.low(i) == "yesterday") || w.len() > 2 && any(v.low(w.len() - 2), &["last"]) && any(v.low(w.len() - 1), &["night", "week", "month", "year", "summer", "winter"])
            || v.low(w.len() - 1) == "ago";
        let subject = match start {
            Some(at) if here(at) => Some(at),
            None if over && !w.iter().any(|x| any(&x.low, JOINERS) || x.gap.contains(',')) && any(v.low(0), SUBJECTS) => Some(0),
            _ => None,
        };
        let verb_of = |at: usize| if any(v.low(at), SUBJECTS) { Some(at + 1) } else { v.subject(at).map(|g| g.end) };
        if let Some(at) = subject.and_then(verb_of) {
            let verb = v.next(at);
            if v.next(at + 1) == "like" {
                return;
            }
            let past = match verb {
                "is" | "am" => Some("was"),
                "are" => Some("were"),
                _ if !any(v.low(at - 1), SUBJECTS) && is(verb, NOUN) => None,
                "has" | "have" => Some("had"),
                _ if kind(verb) & (BASE | THIRD) != 0 && kind(verb) & PAST == 0 => f.plain.get(verb).map(|b| &f.past[b][..]),
                _ => None,
            };
            if let Some(past) = past {
                self.report(p, s, C::TenseShift, at..at + 1, &[past], &format!("The time is over, so the verb is \"{past}\"."));
                return;
            }
        }
        // Two deeds of one person, one after the other.
        const DEEDS: &[&str] = &["walk", "open", "enter", "take", "grab", "run", "sit", "turn", "go", "come", "pick", "put", "close", "leave", "jump", "stand", "pull", "push", "wake", "say", "knock", "climb", "look", "ask", "shout", "fall", "throw", "drop", "smile", "laugh"];
        let Some(at) = verb_of(0).filter(|_| v.low(0) != "it") else { return };
        let first = v.next(at);
        let base = f.plain.get(first).copied().unwrap_or("");
        let k = kind(first);
        const PARTS: &[&str] = &["when", "because", "before", "after", "while", "who", "which", "that", "if", "as", "what"];
        if !any(base, DEEDS) || k & PAST != 0 && k & (BASE | THIRD) != 0 || w[1..].iter().any(|x| any(&x.low, PARTS) || x.gap.contains(',')) {
            return;
        }
        let was = k & PAST != 0;
        for i in 2..w.len().saturating_sub(1) {
            if v.low(i) != "and" {
                continue;
            }
            let at = i + 1;
            let then = v.next(at);
            let Some(&other) = f.plain.get(then).filter(|b| any(b, DEEDS)) else { continue };
            let k2 = kind(then);
            let wrong = match was {
                true => k2 & THIRD != 0,
                false => k2 & PAST != 0 && k2 & BASE == 0,
            };
            if wrong {
                let right = if was { f.past[other].clone() } else if k & THIRD != 0 { with_s(other) } else { other.to_string() };
                let message = format!("The sentence begins with \"{first}\" and goes on with \"{then}\": the time changes.");
                self.report(p, s, C::TenseShift, at..at + 1, &[&right], &message);
                return;
            }
        }
    }
}
