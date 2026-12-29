use std::env;
use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use lockin_crypto::{RelayKey, emergency_message, hex_encode};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("keygen") => keygen(&args),
        Some("sign-reset") => sign_reset(&args),
        Some("submit") => submit(&args),
        _ => {
            eprintln!(
                "usage:\n  lockin-admin keygen --out admin.key\n  lockin-admin sign-reset --key admin.key --generation N --request-code CODE\n  lockin-admin submit --key admin.key --generation N --request-code CODE --relay HOST:PORT"
            );
            ExitCode::from(2)
        }
    }
}

fn keygen(args: &[String]) -> ExitCode {
    let Some(path) = flag(args, "--out") else {
        eprintln!("keygen needs --out");
        return ExitCode::from(2);
    };
    let key = RelayKey::generate();
    if key.store(Path::new(path)).is_err() {
        eprintln!("could not write {path}");
        return ExitCode::from(1);
    }
    println!("{}", hex_encode(&key.public_key()));
    ExitCode::SUCCESS
}

fn sign_reset(args: &[String]) -> ExitCode {
    let Some(path) = flag(args, "--key") else {
        eprintln!("sign-reset needs --key");
        return ExitCode::from(2);
    };
    let Some(generation) = flag(args, "--generation").and_then(|value| value.parse::<i64>().ok())
    else {
        eprintln!("sign-reset needs --generation");
        return ExitCode::from(2);
    };
    let Some(code) = flag(args, "--request-code") else {
        eprintln!("sign-reset needs --request-code");
        return ExitCode::from(2);
    };
    let Ok(key) = RelayKey::load(Path::new(path)) else {
        eprintln!("could not read the admin key");
        return ExitCode::from(1);
    };
    let issued = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
        });
    let message = emergency_message(generation, code, issued);
    let signature = key.sign(&message);
    println!("{}", hex_encode(&message));
    println!("{}", hex_encode(&signature));
    ExitCode::SUCCESS
}

fn submit(args: &[String]) -> ExitCode {
    let Some(path) = flag(args, "--key") else {
        eprintln!("submit needs --key");
        return ExitCode::from(2);
    };
    let Some(generation) = flag(args, "--generation").and_then(|value| value.parse::<i64>().ok())
    else {
        eprintln!("submit needs --generation");
        return ExitCode::from(2);
    };
    let Some(code) = flag(args, "--request-code") else {
        eprintln!("submit needs --request-code");
        return ExitCode::from(2);
    };
    let Some(relay) = flag(args, "--relay") else {
        eprintln!("submit needs --relay");
        return ExitCode::from(2);
    };
    #[cfg(not(feature = "admin"))]
    {
        let _ = (path, generation, code, relay);
        eprintln!("submit needs cargo feature admin");
        ExitCode::from(2)
    }
    #[cfg(feature = "admin")]
    {
        let Ok(key) = RelayKey::load(Path::new(path)) else {
            eprintln!("could not read the admin key");
            return ExitCode::from(1);
        };
        let issued = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| {
                i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
            });
        let message = emergency_message(generation, code, issued);
        let signature = key.sign(&message);
        if !post_reset(relay, generation, &message, &signature) {
            eprintln!("could not submit the reset");
            return ExitCode::from(1);
        }
        println!("{generation}");
        ExitCode::SUCCESS
    }
}

#[cfg(feature = "admin")]
fn post_reset(relay: &str, generation: i64, message: &[u8], signature: &[u8]) -> bool {
    use lockin_proto::relay::v1::SubmitEmergencyResetRequest;
    use lockin_proto::relay::v1::emergency_service_client::EmergencyServiceClient;

    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return false;
    };
    runtime.block_on(async {
        let endpoint = format!("http://{relay}");
        let Ok(endpoint) = tonic::transport::Endpoint::from_shared(endpoint) else {
            return false;
        };
        let Ok(channel) = endpoint.connect().await else {
            return false;
        };
        let mut client = EmergencyServiceClient::new(channel);
        client
            .submit_emergency_reset(SubmitEmergencyResetRequest {
                generation,
                signed_reset: message.to_vec(),
                signature: signature.to_vec(),
            })
            .await
            .is_ok()
    })
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].as_str())
}
