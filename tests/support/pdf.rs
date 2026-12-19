use lopdf::{
    Document, EncryptionState, EncryptionVersion, Object, Permissions, Stream, dictionary,
};

pub const VISIBLE: &str = "Alice Smith DE89370400440532013000";

pub fn invoice_xml(root: &str) -> String {
    format!(
        r#"<i:{root} xmlns:i="urn:invoice"><Party><Name>Alice Smith</Name><IBAN>DE89370400440532013000</IBAN></Party></i:{root}>"#
    )
}

// None draws an image, Some("") draws a blank page.
pub fn pdf(pages: &[Option<&str>], attachments: &[&[u8]], encrypted: bool) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let parent = doc.new_object_id();
    let font = doc.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"});
    let mut kids = Vec::new();
    for page in pages {
        let mut resources = dictionary! {"Font"=>dictionary!{"F1"=>font}};
        let content = match page {
            Some(text) => format!("BT /F1 12 Tf 20 700 Td ({text}) Tj ET"),
            None => {
                let image = doc.add_object(Stream::new(
                    dictionary! {
                        "Type"=>"XObject","Subtype"=>"Image","Width"=>1,"Height"=>1,
                        "ColorSpace"=>"DeviceGray","BitsPerComponent"=>8
                    },
                    vec![0],
                ));
                resources.set("XObject", dictionary! {"Img"=>image});
                "q /Img Do Q".to_owned()
            }
        };
        let stream = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let annotation = doc.add_object(dictionary!{"Type"=>"Annot","Subtype"=>"Text","Contents"=>Object::string_literal("ANNOT_CANARY"), "Rect"=>vec![0.into(),0.into(),10.into(),10.into()]});
        let id = doc.add_object(dictionary!{"Type"=>"Page","Parent"=>parent,"Contents"=>stream,"Resources"=>resources,"Annots"=>vec![annotation.into()]});
        kids.push(id.into());
    }
    doc.objects.insert(parent,dictionary!{"Type"=>"Pages","Count"=>kids.len() as i64,"Kids"=>kids,"MediaBox"=>vec![0.into(),0.into(),612.into(),792.into()]}.into());
    let meta = doc.add_object(Stream::new(
        dictionary! {"Type"=>"Metadata","Subtype"=>"XML"},
        b"<x>XMP_CANARY</x>".to_vec(),
    ));
    let mut catalog = dictionary! {"Type"=>"Catalog","Pages"=>parent,"Metadata"=>meta};
    if !attachments.is_empty() {
        let mut names = Vec::new();
        let mut af = Vec::new();
        for (i, bytes) in attachments.iter().enumerate() {
            let mut stream = Stream::new(
                dictionary! {"Type"=>"EmbeddedFile","Subtype"=>"application/xml"},
                bytes.to_vec(),
            );
            stream.compress().unwrap();
            let file = doc.add_object(stream);
            let name = Object::string_literal(format!("invoice{i}.xml"));
            let spec = doc.add_object(dictionary!{"Type"=>"Filespec","F"=>name.clone(),"AFRelationship"=>"Alternative","EF"=>dictionary!{"F"=>file,"UF"=>file}});
            if i == 0 {
                names.extend([name, spec.into()]);
            }
            af.push(spec.into());
        }
        let leaf = doc.add_object(dictionary! {"Names"=>names});
        catalog.set(
            "Names",
            dictionary! {"EmbeddedFiles"=>dictionary!{"Kids"=>vec![leaf.into()]}},
        );
        catalog.set("AF", af);
    }
    let root = doc.add_object(catalog);
    let info = doc.add_object(dictionary! {"Author"=>Object::string_literal("AUTHOR_CANARY")});
    doc.trailer.set("Info", info);
    doc.trailer.set("Root", root);
    if encrypted {
        let id = Object::string_literal("0123456789abcdef");
        doc.trailer.set("ID", vec![id.clone(), id]);
        let state = EncryptionState::try_from(EncryptionVersion::V1 {
            document: &doc,
            owner_password: "owner",
            user_password: "",
            permissions: Permissions::all(),
        })
        .unwrap();
        doc.encrypt(&state).unwrap();
    }
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    bytes
}
