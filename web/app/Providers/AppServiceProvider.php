<?php

namespace App\Providers;

use App\Services\Mqtt\MqttPublisher;
use App\Services\Mqtt\PhpMqttPublisher;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    /**
     * Register any application services.
     */
    public function register(): void
    {
        $this->app->bind(MqttPublisher::class, fn () => new PhpMqttPublisher(
            host: config('services.mqtt.host'),
            port: config('services.mqtt.port'),
        ));
    }

    /**
     * Bootstrap any application services.
     */
    public function boot(): void
    {
        //
    }
}
