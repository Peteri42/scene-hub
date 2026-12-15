<?php

use App\Http\Controllers\PlaybackController;
use App\Http\Controllers\SceneController;
use Illuminate\Support\Facades\Route;

Route::get('/health', fn () => ['status' => 'ok']);

Route::get('/scenes', [SceneController::class, 'index']);
Route::post('/scenes', [SceneController::class, 'store']);
Route::get('/scenes/{slug}', [SceneController::class, 'show']);
Route::put('/scenes/{slug}', [SceneController::class, 'update']);
Route::delete('/scenes/{slug}', [SceneController::class, 'destroy']);
Route::post('/scenes/{slug}/play', [SceneController::class, 'play']);

Route::post('/stop', [PlaybackController::class, 'stop']);
