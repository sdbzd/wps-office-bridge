use craft_wordmodel::{InlineObject, StoryRef};
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let d=craft_doc_binary::read(&std::fs::read(&args[1]).unwrap()).unwrap();
    let dx=craft_docx::write(&d).unwrap();
    let back=craft_docx::read(&dx).unwrap();
    let pages = |x:&craft_wordmodel::Document| {
        x.body.iter().filter_map(|b|b.as_para()).flat_map(|p|p.objects.iter()).filter_map(|o|match o {
            InlineObject::Field{instr,result,..} if instr.starts_with("PAGEREF ") => Some((instr.clone(), result.clone())),
            _=>None
        }).collect::<Vec<_>>()
    };
    let range_instr=|x:&craft_wordmodel::Document|x.field_ranges(StoryRef::Body).into_iter().map(|r|r.instr).collect::<Vec<_>>();
    let input=range_instr(&d);
    let output=range_instr(&back);
    let page=pages(&back);
    println!("input_ranges={} reread_ranges={} reread_scalar_pageref={} orphan={}/{}",input.len(),output.len(),page.len(),d.has_unbalanced_field_ranges(),back.has_unbalanced_field_ranges());
    if input.iter().any(|f|f.starts_with("TOC")) {
        assert!(!d.has_unbalanced_field_ranges()&&!back.has_unbalanced_field_ranges());
        let inp: Vec<_>=input.iter().filter(|f|f.starts_with("PAGEREF ")).collect();
        if output.len()==1 {
          assert_eq!(page.iter().map(|(i,_)|i).collect::<Vec<_>>(),inp);
          assert!(page.iter().all(|(_,t)|t.parse::<u32>().is_ok()));
        } else {
          assert_eq!(input,output);
        }
    }
    std::fs::write(&args[2],dx).unwrap();
    std::fs::write(format!("{}.reread.docx",args[2]),craft_docx::write(&back).unwrap()).unwrap();
}
