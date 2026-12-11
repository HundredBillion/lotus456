//! Lists the @functions lotus-calc does not calculate, and any that panic
//! when given plain numbers.
use lotus_file::formula::Expr;
use lotus_file::functions::{self, Arity};
use lotus_file::{Address, Workbook};
fn main() {
    let wb = Workbook::default();
    let eng = lotus_calc::Engine::new(&wb);
    let mut missing = 0;
    for n in 0..=functions::LAST {
        let Some(f) = functions::by_number(n) else {
            continue;
        };
        if f.is_internal() {
            continue;
        }
        let name = f.display_name().trim_start_matches('@').to_string();
        let counts = match f.arity() {
            Arity::Fixed(k) => k..=k,
            Arity::Variable { min } => min..=min + 4,
        };
        for k in counts {
            let args = (0..k).map(|_| Expr::Number(1.0)).collect();
            let e = Expr::Function {
                name: name.clone(),
                args,
            };
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                eng.calculate(&e, Address::new(0, 0, 0))
            }));
            match r {
                Err(_) => println!("PANIC {name} with {k} arguments"),
                Ok(lotus_calc::Value::Unsupported(_)) => {
                    println!("{name} (with {k} arguments)");
                    missing += 1;
                    break;
                }
                Ok(_) => {}
            }
        }
    }
    println!("{missing} not calculated");
}
