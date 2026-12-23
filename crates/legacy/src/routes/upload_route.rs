use crate::config::Config;
use crate::handlers; // Assuming handlers::user::complete_signup
use crate::middleware::Authentication; // Import the middleware factory
use actix_web::web; // Need config to initialize middleware

pub fn configure(cfg: &mut web::ServiceConfig) {
    // Retrieve config to pass to middleware factory
    // This assumes config is available during configuration.
    // If not, you might need to use App::configure or pass config differently.
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/uploads").route(
            "",
            web::get()
                .to(handlers::user_handler::generate_profile_image_upload_url)
                .wrap(Authentication::user(app_config.clone())),
        ),
    );
}
