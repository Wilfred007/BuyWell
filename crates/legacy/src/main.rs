#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_assignments)]

use crate::jobs::run_typesense_sync;
use actix_cors::Cors;
use actix_web::{http::header, middleware::Logger, web, App, HttpServer};
use dashmap::DashMap;
use dotenv::dotenv;
use log::info;
use redis::Client as RedisClient;
#[cfg(feature = "clip")]
use services::ClipService;
use services::{
    AdminService, AutomaticLabelService, CloudflareService, ContactMatchingService,
    ContributionService, GeminiService, LabelService, MonnifyService, NotificationService, NotificationSettingsService,
    OtpTrackingService, PermissionService, ProductLikeService, QdrantService,
    RecommendationService, SchedulerService, StoreService, TeamInvitationService,
    TeamManagementService, TypesenseService, UserInteractionService, WalletEventService,
};
use std::env;
use std::sync::Arc;
use hex;

// In your main function or API endpoint

mod config;
mod db;
mod errors;
mod handlers;
mod jobs;
mod middleware;
mod models;
mod routes;
mod services;
mod utils;
mod validation;

use middleware::interaction_tracking::InteractionTracking;
use services::call_service::CallService;
use services::call_settings_service::CallSettingsService;

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    // Install the default crypto provider for rustls (required by AWS SDK)
    // This must be called before any AWS SDK operations
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .expect("Failed to install default crypto provider");

    // Load environment variables from .env file
    dotenv().ok();

    // Initialize server start time for health check
    handlers::health::init_server_start_time();

    // Initialize logger
    env_logger::init_from_env(env_logger::Env::default().default_filter_or("info"));

    // Get database URL from environment
    let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
    let redis_url = env::var("REDIS_URL").expect("REDIS_URL must be set");

    // Create database connection pool with SQLx
    let pool = db::establish_connection_pool(&database_url)
        .await
        .expect("Failed to create database connection pool");

    // --- TEMPORARY SELF-HEALING BLOCK FOR PRODUCTION MIGRATIONS ---
    // Manually certify problematic migrations to stop the crash loop
    log::info!("Checking for production migration sync issues...");
    
    // First, delete the orphaned migration record
    let _ = sqlx::query("DELETE FROM _sqlx_migrations WHERE version = 20260603000000")
        .execute(&pool)
        .await;
    
    let fix_migrations = [
        (20230815000000i64, "initial migration", "96a6cec376807f191e4ff4d33d65d37d6f1b6c334a089359c986ec9aa66ae909adc8fc625acf1bb664d9a3f7dca37359"),
        (20251021121651i64, "add typesense sync tracking", "2c36afddeacfa4e72c074e8659443eb37d4b101f393df580fa1e68ad811179d1c3bf85883e30110bbf9b39c5053a452c"),
        (20251023223534i64, "create services tables", "7c1667662e2a1b40ff1f4991ab83a7b477d3bc2050b682b22f88439d657470c89af6fbd9527bc27d2485f339eb8f727b"),
        // Checksum sync + skip re-exec where group_services / approval columns already applied out-of-band
        (20251027000002i64, "add_group_services", "38cba1ccebe82d5bf8f56249b6e51ec29be188e7ea6dbccc5a547436dd94008952adcf6f80961aad2befd549cd21908c"),
        (20251101190850i64, "add_product_service_approval", "9fa9d31ed5fb381207bade96615d9606c9a3a898fbbeeb8b006c116f9ee1fe6cf83ce0a8d5c1e1706281d2ac9bc97e68"),
        // Contact groups migration (was renamed from 20250331 to 20250420 in production, now back to 20250331 in code)
        (20250420000000i64, "create contact groups", "057805daca155b9df4db402fd5bd8fbd842053ee4599a7597145e81d8f7370a832c949b1f4586b3e9dd321383d3bd54f"),
        // 20260811060000 was applied directly against production on 2026-08-11 (by hand, outside
        // any code deploy) with SQL text that no longer matches this repo's copy of the migration
        // byte-for-byte (comments/whitespace differ; the resulting views/rules table are the same —
        // verified against pg_get_viewdef on 2026-08-23). Recertifying against this file's checksum
        // is what let PR #299 boot instead of panicking with VersionMismatch(20260811060000).
        (20260811060000i64, "unify vendor eligibility rules", "b4a8695db065f5af741ea35ff32cde8b246b47adbde6a5827ac83e2e44d3661220e268a94f75d3dd99d56fe3909c1b68"),
    ];

    for (version, description, checksum_hex) in fix_migrations {
        if let Ok(checksum) = hex::decode(checksum_hex) {
            let _ = sqlx::query(
                "INSERT INTO _sqlx_migrations (version, description, installed_on, success, checksum, execution_time) 
                 VALUES ($1, $2, NOW(), true, $3, 0)
                 ON CONFLICT (version) DO UPDATE SET success = true, checksum = EXCLUDED.checksum"
            )
            .bind(version)
            .bind(description)
            .bind(checksum)
            .execute(&pool)
            .await;
        }
    }
    // -------------------------------------------------------------

    // Run migrations
    info!("Running database migrations");
    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .expect("Failed to run database migrations");

    // Create Redis client
    let redis_client = RedisClient::open(redis_url).expect("Failed to create Redis client");

    // Load application config
    let config = config::Config::from_env();
    let host = config.server.host.clone();
    let port = config.server.port;

    // Create shared service instances
    let pool_arc = Arc::new(pool.clone());
    let redis_arc = Arc::new(redis_client.clone());

    // Initialize call service
    let call_service = Arc::new(CallService::new(pool_arc.clone(), redis_arc.clone()));

    // Initialize call settings service
    let call_settings_service = CallSettingsService::new(pool.clone(), config.clone());

    // Initialize store hours service
    let store_hours_service =
        services::store_hours_service::StoreHoursService::new(pool.clone(), config.clone());

    // Initialize Cloudflare service for file uploads
    let cloudflare_service = Arc::new(CloudflareService::new(config.clone()));

    // Create shared user connection map for WebSocket
    let user_conn_map: handlers::ws_handler::UserConnMap = Arc::new(DashMap::new());

    // Create shared call request map for WebSocket (channel_id -> call_request)
    let call_request_map: handlers::ws_handler::CallRequestMap = Arc::new(DashMap::new());

    // Shared signal map for bulk dispatch loops (channel_id -> mpsc sender)
    let bulk_dispatch_signals: services::call::BulkDispatchSignalMap = Arc::new(DashMap::new());

    // Initialize wallet event service
    let wallet_event_service = Arc::new(WalletEventService::new(user_conn_map.clone()));

    info!("Starting server at http://{}:{}", host, port);
    info!("Binding server to {}:{}", host, port);

    if let Err(e) = run_typesense_sync(&pool, &config).await {
        info!("Failed to run typesense sync: {}", e);
    }

    // The scheduled Vision-label + CLIP-embedding worker no longer runs inside
    // the HTTP server process -- it's the standalone `clip-embedding-worker`
    // binary now (requires --features clip; see crates/legacy/src/bin/clip_embedding_worker.rs).

    let admin_service = Arc::new(AdminService::new(pool.clone(), config.clone()));

    // Initialize CLIP service conditionally using install_enabled flag (disabled by default)
    #[cfg(feature = "clip")]
    let clip_service = if config.clip.install_enabled {
        match ClipService::new(config.clip.clone()) {
            Ok(service) => {
                if let Err(e) = service.initialize().await {
                    log::error!("Failed to initialize CLIP service: {}", e);
                    log::warn!("Application will continue without CLIP embedding capabilities");
                    None
                } else {
                    log::info!("CLIP service initialized successfully");
                    Some(service)
                }
            }
            Err(e) => {
                log::error!("Failed to create CLIP service: {}", e);
                log::warn!("Application will continue without CLIP embedding capabilities");
                None
            }
        }
    } else {
        log::info!("CLIP service is disabled via CLIP_INSTALL_ENABLED=false");
        None
    };

    // Initialize Typesense service
    let typesense_service = Arc::new(TypesenseService::new(config.clone()));

    // Initialize Typesense collections
    if let Err(e) = typesense_service.init().await {
        log::error!("Failed to initialize Typesense collections: {}", e);
        std::process::exit(1);
    }
    log::info!("Typesense collections initialized successfully");

    // Initialize Gemini service
    let gemini_service =
        GeminiService::new(&config.google).expect("Failed to initialize Gemini service");

    // Initialize Permission service and wrap in Arc immediately
    let permission_service = Arc::new(PermissionService::new(pool.clone(), config.clone()));

    // Create team invitation service using the Arc-wrapped permission service
    let team_invitation_service = Arc::new(TeamInvitationService::new(
        pool.clone(),
        config.clone(),
        permission_service.clone(),
    ));

    // Create team management service
    let team_management_service = Arc::new(TeamManagementService::new(
        pool.clone(),
        config.clone(),
        (*permission_service).clone(),
    ));

    // Create chat assignment service
    let chat_assignment_service = Arc::new(services::ChatAssignmentService::new(
        pool.clone(),
        config.clone(),
        permission_service.clone(),
    ));

    // Initialize OTP tracking service
    let otp_tracking_service = Arc::new(OtpTrackingService::new(pool.clone()));

    // Initialize Qdrant service (optional - application can run without it)
    let qdrant_service = match &config.qdrant.api_key {
        Some(api_key) => {
            match QdrantService::new_with_api_key(
                &config.qdrant.url,
                api_key,
                config.qdrant.collection_name.clone(),
            )
            .await
            {
                Ok(service) => {
                    log::info!("Qdrant service initialized successfully with API key");
                    Some(Arc::new(service))
                }
                Err(e) => {
                    log::error!("Failed to initialize Qdrant service with API key: {}", e);
                    log::warn!(
                        "Application will continue without Qdrant vector search capabilities"
                    );
                    None
                }
            }
        }
        None => {
            match QdrantService::new(&config.qdrant.url, config.qdrant.collection_name.clone())
                .await
            {
                Ok(service) => {
                    log::info!("Qdrant service initialized successfully");
                    Some(Arc::new(service))
                }
                Err(e) => {
                    log::error!("Failed to initialize Qdrant service: {}", e);
                    log::warn!(
                        "Application will continue without Qdrant vector search capabilities"
                    );
                    None
                }
            }
        }
    };

    // Initialize notification settings service first
    let notification_settings_service = Arc::new(NotificationSettingsService::new(
        Arc::new(pool.clone()),
    ));

    // Initialize notification service with settings service
    let notification_service = Arc::new(NotificationService::new(
        pool.clone(),
        redis_arc.clone(),
        config.clone(),
    ).with_settings_service(notification_settings_service.clone()));

    // Initialize new interaction and keyword services
    let user_interaction_service = Arc::new(UserInteractionService::new(pool.clone()));
    let product_like_service = Arc::new(ProductLikeService::new(
        Arc::new(pool.clone()),
        user_interaction_service.clone(),
        notification_service.clone(),
    ));
    let keyword_service = Arc::new(LabelService::new_with_typesense(
        pool.clone(),
        (*typesense_service).clone(),
    ));
    let automatic_label_service = Arc::new(AutomaticLabelService::new(
        pool.clone(),
        (*keyword_service).clone(),
    ));

    // Initialize store service
    let store_service = Arc::new(StoreService::new(pool.clone(), config.clone()));

    // Initialize recommendation service
    let recommendation_service = Arc::new(RecommendationService::new(
        pool.clone(),
        (*typesense_service).clone(),
    ));

    // Initialize keyword management service with Typesense
    use services::KeywordManagementService;
    let keyword_management_service = Arc::new(KeywordManagementService::new_with_typesense(
        pool.clone(),
        (*typesense_service).clone(),
    ));

    // Initialize scheduler service
    let scheduler_service = match SchedulerService::new(
        pool.clone(),
        typesense_service.clone(),
        store_service.clone(),
        keyword_service.clone(),
        qdrant_service.clone(),
        Some(keyword_management_service.clone()),
        Some(wallet_event_service.clone()),
    )
    .await
    {
        Ok(service) => {
            let service_arc = Arc::new(service);
            // Start the scheduler
            if let Err(e) = service_arc.start().await {
                log::error!("Failed to start scheduler service: {}", e);
                log::warn!("Application will continue without scheduled keyword assignment");
            } else {
                log::info!("Scheduler service started successfully");
            }
            Some(service_arc)
        }
        Err(e) => {
            log::error!("Failed to initialize scheduler service: {}", e);
            log::warn!("Application will continue without scheduled keyword assignment");
            None
        }
    };

    // Initialize Direct Call service (PSTN fallback - Online-to-Offline calls)
    let direct_call_service = Arc::new(services::DirectCallService::new(Arc::new(
        config.direct_call.clone(),
    )));
    // PSTN Fallback: when callee is offline, dial their phone via Direct Call (Redis queue + worker)
    let pstn_fallback_service = Arc::new(services::PstnFallbackService::new(
        pool.clone(),
        redis_arc.clone(),
        direct_call_service.clone(),
    ));
    pstn_fallback_service.clone().start_worker();

    // Initialize contact matching service
    let contact_matching_service = Arc::new(ContactMatchingService::new(
        pool.clone(),
        redis_client.clone(),
    ));

    // Initialize contact matching service (Bloom filter, etc.)
    if let Err(e) = contact_matching_service.initialize().await {
        log::error!("Failed to initialize contact matching service: {}", e);
        log::warn!("Application will continue without contact matching capabilities");
    } else {
        log::info!("Contact matching service initialized successfully");
    }

    // Initialize Monnify service
    let monnify_service = Arc::new(MonnifyService::new(config.monnify.clone()));
    log::info!("Monnify service initialized successfully");
    
    // Initialize Contribution service
    let contribution_service = Arc::new(ContributionService::new(pool.clone(), user_conn_map.clone()));
    log::info!("Contribution service initialized successfully");

    // Initialize Group Chat Service
    let group_chat_service = services::GroupChatService::new(pool.clone(), config.clone());
    log::info!("Group chat service initialized successfully");

    // Initialize Broadcast Channel Service
    let broadcast_channel_service = services::BroadcastChannelService::new(pool.clone(), config.clone());
    log::info!("Broadcast channel service initialized successfully");

    // Initialize Sequential Routing Service and Timeout Recovery Worker
    use crate::services::call::sequential_routing_service::SequentialRoutingService;
    use crate::jobs::timeout_recovery_worker::TimeoutRecoveryWorker;
    
    let sequential_routing_service = Arc::new(SequentialRoutingService::new(
        pool.clone(),
        redis_arc.clone(),
        Arc::new(config.clone()),
        call_service.clone(),
    ));
    
    // Start timeout recovery worker
    let timeout_worker = Arc::new(TimeoutRecoveryWorker::new(
        sequential_routing_service.clone(),
        user_conn_map.clone(),
    ));
    
    tokio::spawn(async move {
        timeout_worker.start().await;
    });
    log::info!("Timeout recovery worker started successfully");

    info!("Starting server at http://{}:{}", host, port);
    info!("Registering AdminService in app data");

    // CORS allowlist: explicit browser origins only, read from
    // CORS_ALLOWED_ORIGINS (comma-separated). No wildcard — a fintech API must
 // not reflect arbitrary origins. Native apps do not send an
    // Origin header, so they are unaffected; only browser origins are gated.
    let cors_allowed_origins: Vec<String> = env::var("CORS_ALLOWED_ORIGINS")
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if cors_allowed_origins.is_empty() {
        log::warn!(
            "CORS_ALLOWED_ORIGINS is not set — no browser origins will be allowed. \
             Native apps (which send no Origin header) are unaffected. Set it to \
             your admin panel / web frontend origins to enable browser clients."
        );
    } else {
        info!("CORS allowed origins: {}", cors_allowed_origins.join(", "));
    }

    // Start HTTP server
    HttpServer::new(move || {
        // Configure CORS from the explicit allowlist above.
        let mut cors = Cors::default()
            .allowed_methods(vec!["GET", "POST", "PUT", "DELETE", "PATCH", "OPTIONS"])
            // Allow common and custom headers for preflight success
            .allow_any_header()
            // Expose headers that might be needed
            .expose_headers(vec![header::AUTHORIZATION, header::CONTENT_TYPE])
            .max_age(3600);
        for origin in &cors_allowed_origins {
            cors = cors.allowed_origin(origin);
        }

        let app_config = config.clone();

        let app = App::new()
            // Enable logger middleware
            .wrap(Logger::default())
            // Enable CORS middleware
            .wrap(cors)
            // Enable interaction tracking middleware
            .wrap(InteractionTracking::new(user_interaction_service.clone()))
            // Add database connection pool to application state
            .app_data(web::Data::new(pool.clone()))
            // Add Redis client to application state
            .app_data(web::Data::new(redis_client.clone()))
            // Add application config to state
            .app_data(web::Data::new(app_config.clone()))
            // Add services to application state
            .app_data(web::Data::new(call_service.clone()))
            .app_data(web::Data::new(call_settings_service.clone()))
            .app_data(web::Data::new(store_hours_service.clone()))
            .app_data(web::Data::new(cloudflare_service.clone()))
            .app_data(web::Data::new(user_conn_map.clone()))
            .app_data(web::Data::new(call_request_map.clone()))
            .app_data(web::Data::new(bulk_dispatch_signals.clone()))
            .app_data(web::Data::new(wallet_event_service.clone()))
            .app_data(web::Data::new(admin_service.clone()))
            // Configure all other routes (including /v1/ws/call/{channel_id})
            .app_data(web::Data::new(typesense_service.clone()))
            .app_data(web::Data::new(gemini_service.clone()));

        #[cfg(feature = "clip")]
        let app = app.app_data(web::Data::new(clip_service.clone()));

        app
            .app_data(web::Data::new(permission_service.clone()))
            .app_data(web::Data::new(team_invitation_service.clone()))
            .app_data(web::Data::new((*team_management_service).clone()))
            .app_data(web::Data::new(chat_assignment_service.clone()))
            .app_data(web::Data::new(otp_tracking_service.clone()))
            // Add Qdrant service as Option - handlers can check if it's available
            .app_data(web::Data::new(qdrant_service.clone()))
            // Add new interaction and keyword services
            .app_data(web::Data::new(notification_service.clone()))
            .app_data(web::Data::new(user_interaction_service.clone()))
            .app_data(web::Data::new(product_like_service.clone()))
            .app_data(web::Data::new(notification_settings_service.clone()))
            .app_data(web::Data::new(keyword_service.clone()))
            .app_data(web::Data::new(automatic_label_service.clone()))
            .app_data(web::Data::new(recommendation_service.clone()))
            .app_data(web::Data::new(scheduler_service.clone()))
            .app_data(web::Data::new(contact_matching_service.clone()))
            .app_data(web::Data::new(direct_call_service.clone()))
            .app_data(web::Data::new(pstn_fallback_service.clone()))
            .app_data(web::Data::new(monnify_service.clone()))
            .app_data(web::Data::new(contribution_service.clone()))
            .app_data(web::Data::new(Arc::new(services::ContactGroupService::new(pool.clone(), app_config.clone()))))
            .app_data(web::Data::new(group_chat_service.clone()))
            .app_data(web::Data::new(broadcast_channel_service.clone()))
            .configure(routes::configure)
    })
    .bind(format!("{}:{}", host, port))?
    .run()
    .await
}
